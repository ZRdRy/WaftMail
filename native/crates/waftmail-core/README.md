# waftmail-core

The desktop app's data layer and mail protocols for the native (GPUI) client, built from the
app's own Rust sources in `src-tauri/src`:

- the same SQLite database (schema, migrations, queries) and the same models;
- the same mail code: IMAP, POP3, SMTP, the Gmail API and Microsoft Graph, sync and IDLE,
  the outbox and its duplicate-send rules, server-side changes, folder edits, OAuth sign-in.

There is no Tauri, wry or webview anywhere in its dependency tree
(`cargo tree -p waftmail-core | grep -iE "tauri|wry|webkit|webview"` prints nothing). Where the
desktop's files say `tauri::…`, `keyring::…` or `webpki_roots::…`, three small crates in
`native/crates/` stand in (see "Stand-ins" below).

A database written by the app can be read here, and the reverse: it is the same code.

```rust
let core = waftmail_core::Core::open(data_dir)?;          // <data_dir>/waftmail.sqlite
let accounts = core.list_accounts()?;
let folders = core.list_folders(Some(&accounts[0].id))?;  // with unread/total counts
let page = core.list_threads(&ThreadQuery::folder(&folders[0]))?;
let next = core.list_threads(&ThreadQuery::folder(&folders[0]).after(page.last().unwrap()))?;
let detail = core.get_thread_detail(&page[0].id, false)?.unwrap();
let m = detail.messages.last().unwrap();
let body = core.get_message_body(&m.id, m.body_version.unwrap())?;  // stored HTML + text
core.set_read(&[page[0].id.clone()], true)?;               // also set_starred / set_flag
```

The database calls are blocking SQLite work (as on the app's command threads): run them on a
background executor. `Core` is `Clone + Send + Sync`.

## Talking to mail servers (`src/service.rs`, `src/events.rs`)

```rust
let core = Core::open(data_dir)?;
let events = core.events();                    // futures::Stream<Item = MailEvent>, any executor
core.start_mail(MailOptions {
    credentials: CredentialStore::native_dev_keychain(),   // or the default: Memory
    ..Default::default()                                    // background sync + outbox on
})?;
let account = core.add_password_account(request).await?;   // checks IMAP/POP3 + SMTP, first sync
core.set_read(&[thread_id], true)?;                         // now also pushed to the server
let queued = core.queue_delivery(compose_request, 10)?;     // 10 s undo window, then sent
```

`start_mail` does what the desktop does at launch (`run()` in `src-tauri/src/lib.rs`): chooses
the credential store, removes the sample mailbox once a real account exists, backfills security
verdicts, and starts the outbox loop and background sync (first round after 3 s, then every
60 s per account, at once when IDLE reports new inbox mail; the changes waiting in
`pending_ops` go out with each round). Before it runs, the methods below that need a server or
a credential return an error, and the local methods only change the database, as before. One
process runs the mail code for one data directory (the desktop's mail code keeps process-wide
state: the send budget, per-account locks, credential caches).

Every method runs the desktop command of the same name from `src-tauri/src/commands.rs`. The
async ones run on this crate's tokio runtime and return a `Send + 'static` future that can be
awaited on any executor (GPUI's included); the work starts when the method is called and runs
to the end even if the future is dropped, as a desktop command does.

| `Core` | Desktop command | |
| --- | --- | --- |
| `start_mail(MailOptions) -> Result<()>`, `mail_started()` | `run()` setup | see above |
| `provider_presets() -> Vec<ProviderPreset>` | `list_provider_presets` | |
| `discover_autoconfig(email) -> fut Result<AutoconfigResult>` | `discover_email_autoconfig` | reaches the network |
| `test_connection(ServerConfig, email, password, Option<ProviderKind>) -> fut Result<TestConnectionResult>` | `test_imap_connection` | IMAP or POP3, then SMTP; nothing stored |
| `add_password_account(AddPasswordAccountRequest) -> fut Result<Account>` | `add_password_account` | IMAP+SMTP or POP3+SMTP (`server_config.pop3`) |
| `start_oauth_account(ProviderKind, color, reauthorize_id) -> fut Result<Account>` | `start_oauth_account` | default browser + loopback callback; see "OAuth" |
| `update_account_password(id, password, login_name) -> fut Result<Account>` | `update_account_password` | `login_name`: `Some` sets 登录用户名 (empty clears it) and is checked with the password; `None` leaves it |
| `update_account_outgoing(id, Option<OutgoingServer>) -> fut Result<Account>` | `update_account_outgoing` | `Some`: sends through that SMTP server once it takes the saved password; `None`: 仅收信, refused while a mail of the account waits to go out |
| `app_lock() / save_app_lock(record) / clear_app_lock()` | — | 应用锁 (`src/app_lock.rs`): the salted Argon2id hash of the window lock's password and its options, kept as `ui.appLock`; native only |
| `forget_app_lock() -> fut Result<()>` | — | 忘记密码: removes every mailbox of the user's from this computer (`remove_account`), then clears the lock; a mailbox that can't be removed keeps the lock on; the seeded sample mailboxes stay |
| `account_removal_counts(id) -> Result<[i64; 3]>` | `account_removal_counts` | |
| `local_storage_info(id) -> Result<LocalStorageInfo>` | `local_storage_info` | what can be read from the server again (Settings › 本地存储) |
| `clear_local_storage(id, older_bodies) -> fut Result<StorageCleanup>` | `clear_local_storage` | attachment files, and with `older_bodies` the bodies of mail older than the sync range, after checking the server still has them (`UID SEARCH BEFORE`) |
| `remove_account(id) -> fut Result<()>` | `remove_account` | mail, files and credentials; nothing on the server |
| `sync_account(Option<&str>) -> fut Result<usize>` | `sync_account` | one or all accounts, pending changes first |
| `rename_folder(id, name)`, `delete_folder(id) -> fut Result<()>` | `rename_folder`, `delete_folder` (`edit_folder`, `mail::folders::edit_label`) | server first, then local, then a sync |
| `create_folder(account, name) -> fut Result<String>` | `create_folder` (`change_folders`, `mail::folders::create_label`) | the same; answers with the folder's id. So far only the iPhone app offers it |
| `review_sync_ops()`, `dismiss_review_op(id)`, `retry_review_flag(id)` | same | changes that stopped and need the user |
| `load_message_body(id, version) -> fut Result<Option<MessageBody>>` | `get_message_body` | re-downloads bodies removed by storage cleanup |
| `mark_folder_read(..) -> Result<FolderReadResult>`, `restore_unread(ids)` | same | pushed to the server |
| `send_message(ComposeRequest) -> fut Result<SendResponse>` | `send_message` | immediate send |
| `queue_delivery(ComposeRequest, delay_s) -> Result<QueuedDelivery>` | `queue_delivery` | the outbox; result as `MailEvent::Delivery` |
| `undo_scheduled_delivery(id) -> Result<Option<ComposeRequest>>` | `undo_scheduled_delivery` | |
| `prepare_forward_attachments(message_id) -> fut Result<Vec<ComposeAttachment>>` | `prepare_forward_attachments` | |
| `set_url_opener(Option<Arc<dyn Fn(&str) -> io::Result<()>>>)` | (`tauri_plugin_opener`) | who opens OAuth pages |
| `set_window_in_use(bool)` | (`mail_notifications::in_use`) | no new-mail event while a window is in use |
| `sync_statuses() -> Vec<SyncStatusPayload>` | (`main_window::remember_sync_status`) | latest status per account |
| `subscribe(Fn(&MailEvent)) -> Subscription`, `events() -> Events` | (`app.emit`) | see "Events" |

With the mail code started, the existing `set_flag` / `set_read` / `set_starred`,
`mutate_threads`, `discard_drafts` and `restore_messages` also send their changes to the server
soon after (`mail::sync::schedule_follow_up`, as the desktop's `mutate_threads` does: quick
successive changes share one connection; moves read the folders again afterwards).

Sending follows the desktop exactly. Bcc goes only into the SMTP envelope. A message is claimed
before it goes out; `Failed` puts it back in Drafts; `Uncertain` (the server may have it: the
connection broke after the data was handed over) and a send cut off by a quit (found by the
next `Core::open`) are never sent again by themselves: queueing or saving that draft again is
refused, and `edit_local_draft(id, false)` refuses until the user confirms
(`confirm_uncertain = true`). On IMAP accounts the copy in the server's Sent folder is queued as
a pending change that searches Sent by Message-ID before every APPEND, so a lost APPEND
confirmation never stores it twice.

### Events

The desktop's mail code still calls `app.emit("waftmail://…", payload)`; the stand-in hands each
event, as JSON, to the listeners of `Core::subscribe` / `Core::events`, decoded as
`MailEvent`. Listeners run on the emitting thread (usually a mail runtime thread).

| `MailEvent` | Event | When |
| --- | --- | --- |
| `SyncStatus(SyncStatusPayload)` | `waftmail://sync-status` | an account starts/finishes syncing, retries, fails, needs a new password (`needs_reauth`) or the user's review (`needs_review`) |
| `DataChanged(Option<DataChange>)` | `waftmail://data-changed` | stored mail changed: `None` = anything, `Some` = an account, its folders and/or listed conversations |
| `Delivery(SendResponse)` | `waftmail://delivery` | an outbox send finished: `Sent`, `Failed` or `Uncertain` |
| `NewMail(NewMail { count, text, thread, details })` | `waftmail://new-mail` | new unread inbox mail, notifications on, no window in use: show a notification (`text` is the desktop's wording; `thread` is what a click opens; `details` says who wrote and about what, with 显示新邮件详情 on) |
| `Other { name, payload }` | anything else | |

### OAuth

`start_oauth_account` runs the desktop's `mail::oauth::start_pkce_oauth_login`: PKCE, a loopback
listener on 127.0.0.1 (two minutes), the token exchange with Google/Microsoft. The sign-in page
is opened in the default browser (`open` on macOS, `xdg-open`, `rundll32 url.dll` on Windows,
no shell, never a webview), or by whatever `set_url_opener` installed; only `https`, `http`
and `mailto` URLs are handed over. The client ids are the desktop's: `WAFT_GMAIL_CLIENT_ID` /
`WAFT_OUTLOOK_CLIENT_ID` at build time, or the one saved with an account. New Gmail
accounts use IMAP with an app password. Setting a Google client ID alone cannot enable
Google sign-in. Keep `GMAIL_OAUTH_APPROVED` in `src/lib.rs` false until Google approves
the requested scopes. Existing accounts, including those restored through WebDAV,
can still reauthorize with their saved client ID. Token refresh is unchanged.
New Outlook accounts prefer the primary SMTP address reported by Graph over a linked
login address. Reauthorization keeps the original address for existing WebDAV identities.

### Credentials

`credentials.rs` is compiled unchanged; its `keyring::Entry` is `crates/waftmail-keychain`, which
sends every call to the store `MailOptions::credentials` chose, whatever service name the
desktop code passes:

- `CredentialStore::Memory` (the default, and what every test uses): this process only.
- `CredentialStore::native_dev_keychain()`: the OS keychain under the service
  `app.waftmail.native-dev`, never the desktop's entries.
- `CredentialStore::Keychain { service: DESKTOP_SERVICE.into() }` would read and write the
  desktop's own entries (`app.waftmail.desktop`) so the shipping native app can take over its
  accounts. Nothing uses it yet; it is a deliberate later step (macOS may ask the user, since
  the native binary is signed differently).

The store is chosen once per process, before any credential is written. On Windows the
desktop keeps account secrets in DPAPI files of its own (`credentials/windows_store.rs`, under
`dirs::data_local_dir()\app.waftmail.desktop`). Here `dirs` is `crates/waftmail-dirs`, which
answers from the same store: a temporary directory of the process's own for `Memory`,
`%LOCALAPPDATA%\<service>` for `Keychain { service }` (`%LOCALAPPDATA%` itself only for the
desktop's service name), so they never reach the desktop app's directory.

The native app (`apps/waftmail`, `src/main.rs`) starts the mail code for a `--data-dir` with
`CredentialStore::Memory`, or `native_dev_keychain()` with `--keychain native-dev`; any other
`--keychain` value is refused. It does not start it for the seeded sample mailbox (`--seed`),
whose made-up accounts have no servers.

## Stand-ins (`native/crates/`)

| Crate | Named in core's `Cargo.toml` as | Provides |
| --- | --- | --- |
| `waftmail-host` | `tauri` | `AppHandle` (data dir, managed state, event listeners), `Emitter::emit`, `Manager::{manage,state,try_state,path}`, `State`, `async_runtime::{spawn,spawn_blocking,JoinHandle}` on one multi-thread tokio runtime, `OpenerExt::opener().open_url` (default browser), `ipc::Channel` (a callback: the AI commands stream text through it); core also names it `tauri_plugin_opener` |
| `waftmail-keychain` | `keyring` | `Entry` with the calls `credentials.rs` makes, routed as above; the real `keyring` 3.6.3 with the desktop's features behind it |
| `waftmail-dirs` (Windows) | `dirs` | `data_local_dir()` for `credentials/windows_store.rs`, from the store chosen in `waftmail-keychain` (see "Credentials") |
| `waftmail-tls-roots` | `webpki-roots` | `TLS_SERVER_ROOTS` (webpki-roots 1.0.12). Its `test-roots` feature, enabled only in core's dev-dependencies, takes the roots from `SSL_CERT_FILE` when set, so tests can run TLS servers on loopback |

None of them is Tauri, and none links a webview.

## Shared with the app (compiled in place, not copied)

`src/lib.rs` compiles these files through `#[path = "../../../../src-tauri/src"] mod app { … }`,
so their nested modules (`security/phrases.rs`, `db/*.rs`, `mail/pop3/tests.rs`, …) resolve as
in the app:

| File(s) in `src-tauri/src` | What |
| --- | --- |
| `db/mod.rs`, `db/schema.rs`, `db/{account_sync,agent,contacts,folders,seed,storage,todos,triage}.rs` | The whole `Database`: schema, migrations, every query and write |
| `models.rs` | All models (`Account`, `Folder`, `ThreadSummary`, `ThreadDetail`, `MessageDetail`, `MessageBody`, …), public as `waftmail_core::models` |
| `mail/{mod,imap,pop3,smtp,gmail,graph,mime,folders,sync,watch,oauth,authentication,tls,files,cache,unsubscribe}.rs`, `mail/tls/windows.rs` | All of the mail code: protocols, sync, IDLE, pending-change replay, sending, OAuth, TLS, attachment files and caches |
| `credentials.rs`, `credentials/windows_store.rs` (Windows) | Account secrets and API keys (through the keychain stand-in) |
| `providers/presets.rs`, `providers/discovery.rs` | Provider presets, `capabilities_for`, server discovery |
| `privacy.rs`, `security.rs`, `security/phrases.rs`, `sign_in.rs`, `http.rs` | Tracker scan, codes, tokenising; security verdicts; sign-in mail; the pooled HTTP clients |
| `translate.rs`, `ai.rs`, `ai/{failure,quotes,stream}.rs` | Mail translation (Google, DeepL, Microsoft, the AI assistant's model, a custom model; the translation cache) and the AI assistant's client (`chat_completion`, streaming, `parse_json_value`, the security verdicts' model) |

Their commands (`get/save/test_translation_config`, `translate_segments`,
`clear_translation_cache`; `get/save_ai_config`, `test_ai_connection`, `ai_generate_reply`,
`ai_polish_draft`, `ai_ask_mail_selection`, `ai_cancel`, `analyze_email_security`) are taken from
`commands.rs` by `build.rs` and run behind `Core` methods of the same names in
`src/translation.rs` and `src/assistant.rs` (`waftmail_core::assistant::{chat_completion,
parse_json_value}` for the rest). Keys go through `credentials.rs`, so through the store above.

Their unit tests run here too (see "Tests").

## Taken item by item (`build.rs`, `src/shim/mod.rs`)

What the shared files reach as `crate::…` in app files that also hold window, tray, notch,
updater, AI or WebDAV code is taken out of the original files by `build.rs` (parsed with `syn`,
written to `$OUT_DIR/shared/`) and `include!`d by `src/shim/mod.rs`. A change to those items in
`src-tauri/src` reaches this crate on its next build; if one is renamed or removed, the build
stops with a message naming it and the list in `build.rs` to update. Four mechanical changes
are made, none of which changes behaviour: `#[tauri::command]` is dropped; out-of-line `mod x;`
gets an absolute `#[path]`; private items of the app's `lib.rs` become `pub(crate)` (which is
what they are there); and one `async` block is lifted into a function (below).

| Path used by the shared code | Taken from | Items |
| --- | --- | --- |
| `crate::commands` | `commands.rs` | the account, folder, sync, send, draft and attachment commands (`add_password_account`, `remove_account`, `edit_folder`, `mutate_threads`, `sync_account`, `send_message`, `queue_delivery`, `stage_message_files`, `build_rfc822_eml`, … 54 items, listed in `build.rs`) and their `mod tests` |
| `crate::DELIVERY_SLOTS`, `crate::DELIVERY_CHANGED`, the outbox loop | `lib.rs` | the two statics; the `async` block that `run()` spawns as the delivery loop, as `deliver_queued(delivery_app, delivery_db)`; `backfill_security`; `open_startup_database` (tests) |
| `crate::main_window` | `main_window.rs` | `DELIVERY` |
| `crate::mail_notifications` | `mail_notifications.rs` | `message` (the notification's words) |
| `crate::decision` | `decision.rs` (every item) | the decision model whole: settings, requests to the service, the background pass (`schedule`, `backfill`, `retry`) and its status; the decision commands (`get_decision_config` … `get_triage_counts`) are taken into `crate::commands` with the others, and `decision_tests.rs` is compiled whole |
| `crate::todos` | `todos.rs` (every item) | the to-do commands, AI extraction, the automatic scan (`background_scan`, `wake_auto_scan`) and their tests |
| `crate::agent` (macOS), `crate::account_sync` | as before | see shim/agent.rs, shim/account_sync.rs |
| `crate::http` | `http.rs` (whole) | `following()` wrapped: in this crate's unit tests it may return a client that resolves the translation services' fixed host names to a loopback stand-in (`translation_tests.rs`); everywhere else it is the app's own client |
| `crate::perf_tests`, `crate::reliability_tests` (tests) | `perf_tests.rs`, `reliability_tests.rs` | test helpers; the whole regression suite |

Written here instead of taken (the native ends of app-shell features):

- `main_window::remember_sync_status` keeps the latest status per account for
  `Core::sync_statuses`; `announce_delivery` emits `waftmail://delivery` as the desktop does.
- `mail_notifications::announce` makes the desktop's decision (new unread inbox mail,
  notifications on, no window in use) and emits `waftmail://new-mail` instead of showing an OS
  notification; `in_use` reads `Core::set_window_in_use`.
- `sign_in_notch::present` does what the desktop does with the notch off: sign-in mail with a
  code is announced as new mail.
- `desktop_update::begin_activity` always succeeds (no updater).

The shared modules carry `#[allow(dead_code, unused_imports, deprecated, clippy::all)]`: much of
the app's code is used only by the app, and its files are linted where they live (`deprecated`:
rustls marks the ring provider `mail/tls.rs` uses; the app's build reports it).

## Dependencies

Versions and features follow `src-tauri/Cargo.toml`. `native/Cargo.lock` pins the crates that
decide what is stored or sent to the patch versions in `src-tauri/Cargo.lock`: rusqlite 0.41.1
with libsqlite3-sys 0.39.1 (the same bundled SQLite), lettre 0.11.24, mail-parser, async-imap
0.12.0, imap-proto 0.17.0, mail-auth 0.13.3 (with aws-lc-rs 1.19.0), tokio-rustls 0.26.6,
rustls 0.23.48, webpki-roots 1.0.12, keyring 3.6.3, hickory-resolver 0.26.4, psl, dom_query,
csv, hashlink, …. Crates the workspace already had (serde, tokio, chrono, hyper, …) keep the
workspace's versions, a patch or two newer than the app's.

Test builds differ from shipped builds in one way: core's dev-dependencies turn on
`waftmail-tls-roots/test-roots` and lettre's `rustls-native-certs`, so mail TLS trusts the
certificates in `SSL_CERT_FILE` when it is set (rustls-native-certs reads only that file when
the variable is set). Those two features, plus reqwest's `rustls-tls-native-roots` (so the
OAuth token and Graph requests trust the same file), are core's `test-tls-roots` feature,
which the native app turns on in its own `[dev-dependencies]` for its window tests
(`apps/waftmail/tests/mail_app_e2e.rs`, `oauth_app_e2e.rs`). Core's `test-support` feature
adds `Core::insert_account_for_test` (writes an `Account` row and its default folders, so a
test can start from a mailbox in a state the dialogs can't make, such as an OAuth account that
needs reauthorizing); the app turns it on only in `[dev-dependencies]` too.
`cargo build` and the shipped app never get them
(`cargo tree -p waftmail-native -e normal -f "{p} {f}" | grep -E "lettre|tls-roots"` shows
neither; the release binary contains no `SSL_CERT_FILE`).

Keeping it building: a change in `src-tauri/src` that makes a shared file use another
`crate::…` path, a new Tauri call, or a crate not in `Cargo.toml` here, breaks this build until
the item is added to `build.rs` / the shim / a stand-in or the dependency here. Run
`cargo test -p waftmail-core` in `native/` after changing `src-tauri/src`.

## Tests

`cargo test --release -p waftmail-core` runs, with no network beyond 127.0.0.1 and no keychain
(credentials stay in memory):

- the app's own tests of every file compiled here: `reliability_tests.rs` (all of them),
  `decision_tests.rs`, `todos.rs`'s, the mail tests (IMAP, POP3, SMTP, Gmail, Graph, MIME,
  OAuth, sync, IDLE watch, TLS, authentication, unsubscribe, files), `commands.rs` (5),
  discovery, presets, security, sign-in, privacy, http, db, `translate.rs`, `ai.rs` (with its
  loopback `live_tests`). Tests the app marks `#[ignore]` (real servers, CI-made certificates)
  are not run.
- `src/translation_tests.rs`: every translation engine against stand-in services on this
  computer. Google, DeepL's default addresses and Microsoft have fixed addresses in
  `translate.rs`; the test client (see `crate::http` above) sends those names to a loopback TLS
  server whose certificate a test authority made, uses no proxy, and resolves no other name.
  DeepL with an address of its own, the custom model and the assistant's model are reached
  through their settings (`http://127.0.0.1:…`). Checked: each engine's request (method, path,
  headers, form or JSON body, keys) and how its answer is read; Google's per-segment fallback;
  the cache (per engine, model, target and text; forced refresh; clearing); errors (refused
  keys, unreachable services, segment-count mismatches, missing setup before any request,
  plain `http` refused off loopback); the engine test with a typed, unsaved key; keys kept in
  the credential store and never in the database.
- `tests/mail_e2e.rs`, against loopback TLS servers (`tests/support/mock_servers.rs`: IMAP with
  IDLE/MOVE/APPEND/RENAME/DELETE, SMTP, POP3) and a certificate authority made for the run:
  connection tests (wrong password, untrusted certificates refused before any command or
  password is sent), adding an IMAP and a POP3 account, sync into `list_threads`, a queued
  reply with To/Cc/Bcc, an attachment and reply headers (envelope, headers, no Bcc in the data,
  attachment bytes, one Sent copy kept with Bcc, the original marked answered), a lost APPEND
  confirmation not stored twice, an unknown-outcome send never retried and refused until
  confirmed, an immediate send, read/star/archive/delete pushed (`UID STORE`, `UID MOVE`),
  folder rename and delete, IDLE new mail synced and announced (and not while a window is in
  use), storage cleanup of older bodies (`local_storage_info`, `clear_local_storage`, checked
  with `UID SEARCH BEFORE`) and `load_message_body` downloading such a body again, account
  removal. The mock IMAP server's `UID SEARCH` understands `ALL`, `HEADER`, `UID` and `BEFORE`
  (by the message's Date header). A test can change the password the IMAP and SMTP servers
  accept while they run (`ImapState::password`, `SmtpState::password`), have the IMAP server
  carry out the next `UID MOVE` and drop the connection before confirming it
  (`ImapState::lose_next_move_reply`, as `lose_next_append_reply` does for APPEND) or refuse
  `UID STORE` (`ImapState::refuse_store`). `TestTls::acceptor_for`
makes a server certificate for any other names (signed by the same authority), for stand-ins
of fixed hosts.
- The native app's `tests/mail_app_e2e.rs` uses the same servers with the window
  (`--demo mail-e2e`, see `apps/waftmail/src/app/mail.rs`): the account added through
  添加邮箱账号 (a refused test, then the right password), the password changed on the server
  and the new one entered in 更新密码, a reply and a forward with the original's attachment
  (bytes checked at the SMTP server), the account removed.
- The native app's `tests/accounts_app_e2e.rs` (`--demo mail-accounts-e2e`,
  `mail-review-retry-e2e`, `mail-receive-only-e2e`, `apps/waftmail/src/app/mail/accounts_e2e.rs`), pressed with real
  clicks and keys through the window's own event dispatch (`app/mail/probe.rs`): the mailbox
  added with Return in the password field (its last word composed in an input method first,
  and Return while composing adds nothing), every way in to 添加邮箱账号, 本地存储's cleanups
  and their three outcomes, an archive whose confirmation was lost settled with 采用服务器状态,
  and a star refused five times sent again with 重新提交. A mailbox added with 仅收信，不配置
  SMTP ticked (the SMTP fields hidden, 测试收信连接 passing on the IMAP server alone) is stored
  by the desktop's `add_password_account` with `receiveOnly` and no outgoing server, syncs, and
  is tagged 仅收信 in Settings › 账号; one added with the box clear keeps its SMTP server, and the
  mock SMTP server sees no login before it. On `--seed`'s sample mailboxes
  (`--demo mail-groups-e2e`, no servers), 编辑邮箱's 邮箱分组 suggests the groups saved
  through core and takes one with Return and another with a click. The test
  answers the run's requests for changes on the servers with files in `WAFT_E2E_ACK_DIR`. A click
  waits for its target to stay put (a strip still opening would move away from it), and the
  cleanups start only once the desktop's background sync has picked the mailbox up and its
  first syncs are over, so the next one (a minute later) cannot free pages or notice the deleted
  mail between them. Each toast shown is printed, and a failure prints what the window showed.
- The native app's `tests/oauth_app_e2e.rs` (`--demo mail-oauth-e2e`,
  `apps/waftmail/src/app/mail/oauth_e2e.rs`): an Outlook mailbox that needs reauthorizing
  (`insert_account_for_test`), declined and then accepted through 重新授权 in the strip under
  the list. The app is given a URL opener that prints the authorization page instead of opening
  a browser; the test plays the browser (checks the PKCE request: client id, S256 challenge,
  scopes, `login_hint`, loopback `redirect_uri`, state) and calls the loopback callback. The
  token and Graph requests go to `login.microsoftonline.com` and `graph.microsoft.com`
  (fixed in `oauth.rs`) through `HTTPS_PROXY`, a loopback CONNECT proxy in the test that admits
  only those two names and answers them itself with a certificate from the run's authority
  (the code verifier is checked against the challenge). With an Outlook client id built in
  (`WAFT_OUTLOOK_CLIENT_ID`) it also adds a new Outlook mailbox through 添加邮箱账号; without
  one that button is off, as in the app.
- `src/service.rs`: OAuth sign-in through the URL opener and the loopback callback (declined,
  wrong state), without network.

## The local API (`src/api.rs`)

Named after the app's Tauri commands (`src-tauri/src/commands.rs`, `src/lib/tauri.ts`); each
runs the same `Database` method as the command, without events.

| `Core` | App command | Notes |
| --- | --- | --- |
| `open(data_dir)` | startup: `open_startup_database` in `lib.rs` (schema + migrations, security rule-set refresh, interrupted sends marked uncertain) | the rest of startup is `start_mail`; sample seeding and attachment sweeps are not run |
| `list_accounts()`, `list_folders(account)`, `list_threads(&ThreadQuery)` | same | |
| `get_thread_detail(id, spam)` | `get_thread_detail` | bodies are empty, as in the app; read them with `get_message_body` |
| `get_message_body(id, version)` | `get_message_body` (database half) | `load_message_body` also re-downloads evicted bodies |
| `set_flag` / `set_read` / `set_starred`, `mutate_threads`, `discard_drafts`, `restore_messages` | `mutate_threads`, … | queued in `pending_ops` as in the app; sent to the server once `start_mail` ran |
| `save_draft`, `draft_request`, `edit_local_draft`, `stage_attachment` | same | |
| `update_folder_meta`, `set_folder_hidden` | same | local only, as in the app |
| `suggest_contacts`, `search_messages`, `link_warning`, `settings`, `save_settings`, `ui_value` | same | |
| `count_pending_ops(account)` | (the app's status) | |
| `update_settings`, `edit_account_profile`, `edit_mailbox_profile` (`src/settings.rs`) | `save_settings`, `edit_account_profile` | keep fields this build doesn't know; a profile edit made elsewhere meanwhile is not overwritten; a change to 自动提取待办 or its range wakes the to-do scan, as the app's command does |
| `decision_config`, `save_decision_config`, `test_decision_connection`, `decision_backfill`, `decision_status`, `decision_retry`, `set_thread_triage`, `triage_counts`, `message_triage`, `decision_check_draft` (`src/decision_model.rs`) | `get_decision_config`, … `decision_check_draft` | the commands themselves; events `waftmail://decision-status`, `decision-backfill`, `data-changed` as in the app. With `start_mail` (background sync on), a pass 8 s after the start and after each sync |
| `list_mail_todos`, `add_mail_todo`, `update_mail_todo`, `rename_mail_todo`, `extract_mail_todos` (`src/todo_list.rs`) | same | the commands themselves; `waftmail://todos-changed` as in the app. With `start_mail` (background sync on), the automatic scan (every 60 s, after sync, when its settings change) |

`ThreadSummary.labels` holds remote names (for Gmail, label ids such as `Label_2`); show the
`Folder` with that `remote_name` and `role == "label"`.

Do not open a data directory the desktop app is using at the same time: like the app's startup,
`Core::open` assumes no send is in flight. The app keeps its data in the platform app-data
directory for the identifier `app.waftmail.desktop` (e.g. `~/Library/Application Support/app.waftmail.desktop` on macOS).

## On the iPhone (`mobile/ios`)

The iPhone app links this crate into a static library that Swift calls
(`mobile/ios/Bridge/README.md`). What is different when it is built for iOS:

- **Passwords**: `waftmail-keychain` saves them readable from the first unlock after a restart on
  (`kSecAttrAccessibleAfterFirstUnlock`), so that mail can be fetched while the phone is locked.
- **Sign-in mail** is announced as `waftmail://sign-in-notch`, as on macOS, and also while the
  app is in use. The event names the letter and its conversation.
- **Local network**: the system is asked for access to a WebDAV device at home, as on macOS
  (`local_network/probe.m`).
- **Links and files**: there is no command that opens them; the app sets `set_url_opener` and
  `set_file_opener`.

Only the iPhone app calls these:

| `Core` | |
| --- | --- |
| `find_messages(&FindRequest)`, `find_attachments(query, account, limit)` (`src/db_phone.rs`) | search with the newest mail first and every filter applied before the limit; search over file names |
| `outbox_count()` (`src/db_phone.rs`) | messages queued or going out right now |
| `follow_moved_files()` (`src/db_phone.rs`) | corrects the stored paths of attachments after iOS moved the app's folder; before `start_mail` |
| `sweep_files()` (`src/service.rs`) | removes attachment files and staged files nothing refers to, as the desktop does after its start |
| `scan_recent_todos(account)` (`src/todo_list.rs`) | the automatic to-do scan at the user's request, over opened mail too |
| `allow_image_sender(email)` (`src/settings.rs`) | always loads a sender's pictures |

The feature `sample-mail` (`src/sample_mail.rs`) stores a fictional mailbox and plays its server,
for Debug builds of that app. After changing shared code,
`cargo check -p waftmail-core --target aarch64-apple-ios` says whether it still builds for iOS.

## Sample data

`waftmail_core::sample::seed_ui_fixture` fills an empty database from
`native/fixtures/ui/main-window.json` (2 accounts, their folders, 16 conversations t01–t16 with
bodies from `native/fixtures/mail/*.html`) through the database's own `insert_account`,
`ensure_default_folders`, `upsert_folder`, `update_folder_meta` and `upsert_message`. The Gmail
account's rows are shaped as Gmail sync writes them (`{account}:gmail:{id}` messages, label
folders keyed by label id, threads by Gmail thread id), the IMAP account's as IMAP sync does
(`{folder}:imap:{uidvalidity}:{uid}`, threads by References). Conversations with `count` > 1
get earlier messages alternating with the owner's replies (kept in Sent). Each fixture body is
stored as HTML with a plain-text alternative made by mail-parser's `html_to_text`, as the app
does elsewhere. It refuses a database that already has an account.

```sh
cargo run -p waftmail-core --example seed -- /path/to/new/dir   # refuses an existing waftmail.sqlite
```

Counts are the database's own: the inbox, label and starred counts follow the 16 threads
(acct-personal inbox 3 unread / 13, acct-work 1 / 3, 账单 1 / 3, 旅行 0 / 1). The fixture's own
`unread`/`total` numbers for inbox, sent and drafts are not backed by threads and are not
reproduced. `tests/sample_roundtrip.rs` seeds a scratch directory and checks accounts, folders,
every thread row, paging, filters, every conversation and body, flag changes and reopening
against the fixture.


## Not included yet

- **Attachment-cache maintenance**: the desktop's startup sweeps (`cache::migrate_all_previews_and_compact`, `sweep_all_orphan_attachments`, `files::sweep_staged`) are compiled but not scheduled; the staged-file sweep needs to know whether a compose window is open. `sweep_files` runs the last two for the iPhone app.
- **WebDAV account and credential sync**: `account_sync/` (uses `AppHandle`, `State`, credentials, argon2/chacha20poly1305). Only its stored state types are compiled here.
- **Sign-in notch, OS notifications, tray, menu bar, updater, autostart, agent bridge**: app-shell features. New mail is reported as `MailEvent::NewMail` for the native app to show (the window only logs it so far).
- **Windows**: this crate builds and its tests run on GitHub's Windows runners (`.github/workflows/native.yml`; results in `docs/native-rewrite/06-platform-ci.md`). The mail code there verifies certificates through Windows, as the desktop does (`mail/tls.rs`), which the loopback tests' own authority is not part of.
