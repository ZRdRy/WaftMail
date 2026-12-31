# Waft's mail code for the iPhone app

`libwaft_core.a`: the desktop app's mail code (`native/crates/waftmail-core`, which compiles
`src-tauri/src` in place) behind three C functions, declared in
[`include/waft_core.h`](include/waft_core.h). Swift calls a method by name with JSON and gets
JSON back; `Shared/Core/CoreClient.swift` gives each call its Swift types. No mail logic lives
here.

| File | |
| --- | --- |
| `src/lib.rs` | the C functions |
| `src/bridge.rs` | opening the mailbox, running a call, answering it |
| `src/methods.rs`, `src/methods/` | every method Swift can call, one file per area |
| `src/params.rs`, `src/events.rs` | parameters, answers and errors; events |
| `src/mail_html.rs`, `src/head_style.rs` | a mail body made safe for a web view, with the style sheets of its head |
| `src/demo.rs`, `src/demo/` | the fictional mailbox of Debug builds |

## Starting

`waft_start` takes a JSON object and a listener, and opens the mailbox once per process. It
returns null, or `{"stage", "detail"}` when the mailbox could not be opened; the app may then
try again. That is also what happens before the phone was unlocked for the first time after it
was switched on: iOS keeps the files closed until then.

| Option | |
| --- | --- |
| `dataDir` | the database, attachments, files picked for a message |
| `filesDir` | where saved attachments and exported mail go |
| `language` | the interface language. The first start adopts it, together with 10 seconds to undo sending and notifications that say what a message is about. Later starts change nothing |
| `keychainService` | the keychain service passwords are kept under; `null` keeps them in this process |
| `backgroundSync` | look for new mail every minute while the app runs; `true` when left out |
| `demo` | open the fictional mailbox |

iOS moves the app's folder when it updates the app or restores a backup, so every start corrects
the stored paths of the attachments. A few seconds later it removes files nothing refers to any
more.

## Calling

`waft_call(id, method, params)` returns at once. The listener gets the answer under the same id,
exactly once, as `WAFT_RESULT` or `WAFT_ERROR`, on one of the mail code's own threads. Calls run
side by side.

```
list_threads    {"query": {"folderRole": "inbox", "limit": 30}}
mutate_threads  {"threadIds": ["…"], "change": {"action": "snooze", "until": 1798700400000}}
queue_delivery  {"req": {"accountId": "…", "to": ["ana@example.com"], "subject": "Hi"}, "delaySeconds": 10}
```

- **Methods** have the names of the Rust ones, which `native/crates/waftmail-core/README.md`
  explains. Parameters have the names of the Rust ones in camelCase, and a struct is nested
  under the name of its parameter (`query`, `req`, `change`).
- **Values:** structs and enums cross in camelCase, `()` as `null`, tuples as arrays, times as
  milliseconds since 1970. `null` means the same as leaving a key out. What may be left out
  takes its default; what may not is named in the error.
- **Errors** are a string for the user, in the mail code's own Chinese (`CoreText.swift`
  translates it), or for an AI call an object with `kind`, `message` and `detail`. A panic is the
  error of its call and ends nothing else.
- **Text written bit by bit:** `ai_generate_reply`, `ai_polish_draft` and `ai_ask_mail_selection`
  also send `WAFT_PARTIAL`, each time the whole text so far. `ai_cancel` with their `requestId`
  stops them.
- **Files** cross as paths (`stage_attachment`, `save_attachment_to_downloads`), small pictures
  in base64.

Three methods exist only here: `prepare_mail_html`, which makes a mail body safe for the reader's
web view and counts the pictures and trackers it kept out (its rules are described in
`src/mail_html.rs`), `is_tracker`, which knows the address of a tracker where the style sheet of a
mail asks for one, and `mail_text`, the plain text of a body.

## Events

What the mail code reports on its own arrives as `WAFT_EVENT`, `{"name", "payload"}`.

| Name | Payload | |
| --- | --- | --- |
| `data-changed` | an account, folders and conversations, or `null` for anything | stored mail changed. Not sent after `save_draft`: whoever saves reads again |
| `sync-status` | `SyncStatusPayload` | an account starts or ends syncing, fails, or needs its password |
| `new-mail` | count, text, conversation, sender and subject | unless the app is in use (`set_window_in_use`) |
| `sign-in-notch` | the code or link of a sign-in letter, and its ids | sent instead of `new-mail`, also while the app is in use |
| `delivery` | `SendResponse` | a message left the outbox, or could not |
| `todos-changed`, `decision-status`, `ai-config-changed`, `account-sync-changed`, `mail-credential-sync-changed` | | read the matter again |
| `decision-backfill`, `local-network-waiting` | `true`, then `false` | older mail is being sorted; iOS is asking whether Waft may use the local network |
| `open-url`, `open-file` | `{"url"}`, `{"path"}` | a sign-in page or a file to show |

## The fictional mailbox

`"demo": true` fills an empty mailbox from `../Fixtures` and works without a network. Only
libraries built with the feature `demo` have it; a release build contains neither its code nor
its texts. The database, search, drafts, the outbox and the security checks are the real ones.
Servers and services are played by `src/demo/`, and a test makes sure that no method is
forgotten. `demo_receive` delivers the next letter that is on its way, a login code first.

What is typed decides how a set-up goes:

| Typed | |
| --- | --- |
| password `wrong` | refused |
| `…@studio.example`, `@receive.example`, `@pop.example`, `@office.example` | servers found: complete, only for receiving, only POP3, an Outlook mailbox |
| `…@proton.example`, `@expired.example`, any other | no standard servers; an expired certificate; addresses to check |
| a WebDAV address with `backup` in it | a folder another computer has written to; any other is empty |
| a WebDAV address at home (`https://nas.local/…`) | a certificate to trust first |
| the recovery key in `../Fixtures/answers.json` | brings the passwords back; one with `wrong` in it does not |

## Building

Xcode runs `../scripts/build-core.sh` before it compiles the app. By hand, from `mobile/ios`:

```sh
./scripts/build-core.sh sim             # or: device; and: release
```

It uses the Rust version in `rust-toolchain.toml` and prints where the library is. The app links
it with the Security, SystemConfiguration and Network frameworks. `Cargo.lock` keeps the versions
`native/Cargo.lock` pins: after a change there, copy it here and let `cargo build` drop what this
library does not use.

## Testing

```sh
cargo test
```

runs on the Mac through the C functions, in temporary folders, with passwords in memory and
without a network. One of the tests compares the method names with those in `CoreClient.swift`.

How the mail code behaves on iOS itself is tested in a running simulator. `simctl` starts the
programs whose paths `cargo` prints:

```sh
cd native
export IPHONEOS_DEPLOYMENT_TARGET=26.0
cargo test -p waftmail-core --target aarch64-apple-ios-sim --no-run --test mail_e2e --test webdav_e2e
xcrun simctl spawn booted <path>
```

The keychain has a test of its own; `native/crates/waftmail-keychain/tests/ios.rs` says how to
run it.

## Adding a method

1. Add a line with its name to the `METHODS` of its area in `src/methods/`: `Now` for work on the
   database or the disk, `Later` for work that talks to a server, `Written` for an answer that is
   written bit by bit. Structs that Rust cannot turn into JSON itself are converted there.
2. If it asks a server for something, give the fictional mailbox an answer in `src/demo/`. A test
   fails until it has one.
3. Add the typed method to `Shared/Core/CoreClient.swift`.
