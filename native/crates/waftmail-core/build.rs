//! Takes named items out of the desktop app's own sources (`src-tauri/src`) so the shims in
//! `src/shim/` compile the very same definitions instead of copies.
//!
//! Most of the app's mail code is compiled in place (see `src/lib.rs`). What it reaches
//! through `crate::…` in files that also hold window, tray or AI code (the account, folder,
//! sync and send commands in `commands.rs`, the outbox loop in `lib.rs`, …) is taken out item
//! by item here: each entry names the file and the items; they are parsed with `syn`,
//! printed into `$OUT_DIR/shared/<out>` and `include!`d by a shim. A fix to one of these
//! items in `src-tauri/src` reaches the native client on its next build. If an item is
//! renamed or removed, this script stops the build and says which.
//!
//! Four mechanical changes are made to what is taken, none of which changes behaviour:
//! `#[tauri::command]` attributes are dropped (they only register a function with Tauri's
//! IPC); out-of-line `mod x;` declarations get the absolute `#[path]` of their file (the
//! copy lives in `$OUT_DIR`); private items of the app's crate root are made `pub(crate)`,
//! which is what they are in effect there (see `open_to_crate`); and a `block` selector
//! lifts an `async` block out of the function that spawns it into a function of its own
//! (see `select_block`).

use std::path::{Path, PathBuf};

struct Extract {
    /// File written under `$OUT_DIR/shared/`.
    out: &'static str,
    /// Source file, relative to `src-tauri/src`.
    source: &'static str,
    /// `fn x`, `const X`, `static X`, `type X`, `struct X`, `enum X`, `mod x`, `impl X` (every
    /// inherent impl block of `X`), `impl Trait for X`, `impl X::method` (only that method),
    /// `block <fn> <MARKER> => <signature>` (see `select_block`), or `*`: every item of the
    /// file except those named in `except`.
    items: &'static [&'static str],
    /// With `*`: items left out, in the same selector syntax, plus `use *` (every `use` item).
    except: &'static [&'static str],
}

const NONE: Extract = Extract { out: "", source: "", items: &[], except: &[] };

const EXTRACTS: &[Extract] = &[
    // The account, folder, sync, send and draft commands, as the window calls them. Window,
    // tray and WebDAV commands stay out; translation and AI commands are taken below.
    Extract {
        out: "commands.rs",
        source: "commands.rs",
        items: &[
            "struct AppState",
            "fn list_provider_presets",
            "fn discover_email_autoconfig",
            "fn get_domain_icon",
            "fn test_imap_connection",
            "fn check_password_connection",
            "fn verify_password_connection",
            "fn add_password_account",
            "fn start_oauth_account",
            "fn update_account_password",
            "fn require_unchanged_account",
            "fn update_account_outgoing",
            "fn password_update_target",
            "fn store_account_password",
            "fn retire_demo_after_real_account",
            "fn retire_demo_mailbox",
            "fn remove_cached_files",
            "fn review_sync_ops",
            "fn dismiss_review_op",
            "fn retry_review_flag",
            "fn account_removal_counts",
            "fn local_storage_info",
            "fn clear_local_storage",
            "fn remove_account",
            "fn create_folder",
            "fn rename_folder",
            "fn delete_folder",
            "fn edit_folder",
            "fn change_folders",
            "fn get_message_body",
            "fn load_inline_images",
            "fn set_message_spam",
            "fn undo_message_spam",
            // The reader's 核验这封邮件的发件域 (src/mail_security.rs).
            "fn verify_sender_domain",
            "fn mutate_threads",
            "fn move_with_undo",
            "fn undo_moves",
            "fn discard_drafts",
            "fn restore_messages",
            "fn follow_up_moves",
            "fn push_flag_changes",
            "fn mark_folder_read",
            "fn restore_unread",
            "fn sync_account",
            "fn send_message",
            "fn save_draft",
            "fn queue_delivery",
            "struct QueuedDelivery",
            "fn undo_scheduled_delivery",
            "fn edit_local_draft",
            "fn persist_draft",
            "fn persist_draft_checked",
            "fn attachment_dir",
            "fn resolve_attachment_file",
            "fn stage_message_files",
            "fn prepare_forward_attachments",
            "fn open_warning",
            // The reader's attachment and export actions (open with the system app after the
            // risk check, save to Downloads, the .eml export and its preview), run by
            // src/reader_files.rs.
            "fn open_attachment",
            "struct SavedFile",
            "fn save_attachment_to_downloads",
            "enum UnsubscribeOutcome",
            "fn unsubscribe_plan",
            "fn unsubscribe_message",
            "fn sanitize_header_value",
            "fn format_participant_header",
            "fn build_rfc822_eml",
            "fn get_message_raw_source",
            "fn export_message_eml",
            // The optional decision model's commands (`decision.rs` is taken whole below), run
            // by src/decision_model.rs as the window invokes them.
            "fn get_decision_config",
            "fn decision_config_from",
            "fn save_decision_config",
            "fn decision_backfill",
            "fn test_decision_connection",
            "fn decision_check_draft",
            "fn get_decision_status",
            "fn decision_retry",
            "struct ThreadTriageChange",
            "fn set_thread_triage",
            "fn get_message_triage",
            "struct TriageCounts",
            "fn get_triage_counts",
            "mod tests",
        ],
        ..NONE
    },
    // The outbox: the send budget, the wake-up signal and the delivery loop the app spawns
    // in `run()`'s setup, lifted out as `deliver_queued`. Also the security backfill and,
    // for the app's own tests, the startup database check.
    Extract {
        out: "lib.rs",
        source: "lib.rs",
        items: &[
            "static DELIVERY_SLOTS",
            "static DELIVERY_CHANGED",
            "block run DELIVERY_SLOTS => async fn deliver_queued(delivery_app: tauri::AppHandle, delivery_db: crate::db::Database)",
            "fn backfill_security",
            "struct StartupIssue",
            "fn open_startup_database",
        ],
        ..NONE
    },
    // The event a finished queued send is announced with.
    Extract { out: "main_window.rs", source: "main_window.rs", items: &["const DELIVERY"], ..NONE },
    // The words of the new-mail notification.
    Extract { out: "mail_notifications.rs", source: "mail_notifications.rs", items: &["fn message"], ..NONE },
    // Translation and the AI assistant (`ai.rs` and `translate.rs` are compiled whole, see
    // src/lib.rs): the commands the window calls for them, run by src/translation.rs and
    // src/assistant.rs.
    Extract {
        out: "translation_commands.rs",
        source: "commands.rs",
        items: &[
            "fn get_translation_config",
            "fn save_translation_config",
            "fn test_translation_config",
            "fn translate_segments",
            "fn clear_translation_cache",
        ],
        ..NONE
    },
    Extract {
        out: "ai_commands.rs",
        source: "commands.rs",
        items: &[
            "fn get_ai_config",
            "fn save_ai_config",
            "fn test_ai_connection",
            "fn stream_to",
            "fn ai_generate_reply",
            "fn ai_polish_draft",
            "fn ai_ask_mail_selection",
            "fn ai_cancel",
            "fn analyze_email_security",
        ],
        ..NONE
    },
    // The optional decision model (`decision.rs`), whole: its settings, the requests to the
    // service, the background pass over new inbox mail and its status. With its `use` lines.
    Extract { out: "decision.rs", source: "decision.rs", items: &["*"], except: &[] },
    // To-dos (`todos.rs`), whole: the commands the window calls, the AI extraction (manual and
    // the automatic background scan) and their tests. With its `use` lines.
    Extract { out: "todos.rs", source: "todos.rs", items: &["*"], except: &[] },
    // The local Agent bridge (`agent/mod.rs`): the protocol, the socket server, `serve`,
    // `dispatch` and the two settings commands, i.e. every item but its `use` lines and its
    // child modules, which src/shim/agent.rs compiles in place (`cli.rs`, `mail.rs`,
    // `tests.rs`) next to the stand-ins for what the items reach in Tauri. An item added
    // there comes along by itself.
    Extract {
        out: "agent.rs",
        source: "agent/mod.rs",
        items: &["*"],
        except: &["use *", "mod cli", "mod mail", "mod tests", "fn pipe_runtime"],
    },
    // WebDAV account sync (`account_sync/mod.rs` and `vault/mod.rs`): every item, the commands
    // with them (run by src/webdav.rs, as the window invokes them), and their `use` lines. The
    // child modules (`crypto`, `dav`, `plan`, `trust`, `tests`; `backup`, `format`, `tests`)
    // are compiled in place by src/shim/account_sync.rs, which also holds `vault`.
    Extract {
        out: "account_sync.rs",
        source: "account_sync/mod.rs",
        items: &["*"],
        except: &["mod crypto", "mod dav", "mod plan", "mod trust", "mod tests", "mod vault"],
    },
    Extract {
        out: "account_sync_vault.rs",
        source: "account_sync/vault/mod.rs",
        items: &["*"],
        except: &["mod backup", "mod format", "mod tests"],
    },
    // Reaching a NAS on the person's network (`local_network.rs`), with its tests, but for the
    // command that opens System Settings (see src/shim/local_network.rs).
    Extract {
        out: "local_network.rs",
        source: "local_network.rs",
        items: &["*"],
        except: &["fn open_local_network_settings"],
    },
    // What the app shows outside its window (src/system.rs): the tray menu's words and its
    // unread mark, the macOS menu bar item's words and bubble, the sign-in notch (the choice
    // of letter, the sender check for links, its words), and the autostart entries. With
    // their tests.
    Extract {
        out: "tray.rs",
        source: "tray.rs",
        items: &[
            "const UNREAD_DOT_CENTER",
            "const UNREAD_DOT_RADIUS",
            "const UNREAD_GAP_RADIUS",
            "const UNREAD_DOT_COLOR",
            "fn labels",
            "fn tooltip",
            "fn unread_tooltip",
            "fn unread_icon",
            "mod tests",
        ],
        ..NONE
    },
    Extract {
        out: "menu_bar.rs",
        source: "menu_bar.rs",
        items: &["fn count_label", "fn compose_label", "fn bubble_text", "fn unread_line", "mod tests"],
        ..NONE
    },
    Extract {
        out: "sign_in_notch.rs",
        source: "sign_in_notch.rs",
        items: &[
            "fn present",
            "struct Words",
            "fn words",
            "struct Notch",
            "fn notch",
            "fn show",
            "fn sender_auth",
            "mod tests",
        ],
        ..NONE
    },
    Extract {
        out: "autostart.rs",
        source: "autostart.rs",
        items: &[
            "fn args_request_minimized",
            "fn launched_minimized_from_args",
            "fn windows_run_command",
            "fn escape_xml",
            "fn macos_launch_agent_plist",
            "fn escape_desktop_exec",
            "fn linux_desktop_entry",
            "fn write_or_remove_file",
            "mod tests",
        ],
        ..NONE
    },
    // The update guard (`desktop_update.rs`): the activity count that keeps an update waiting
    // while a send or an account change runs, the restart helper that reopens the installed
    // app, and their tests; every item but the four Tauri commands, whose native ends are in
    // src/updater.rs.
    Extract {
        out: "desktop_update.rs",
        source: "desktop_update.rs",
        items: &["*"],
        except: &[
            "fn desktop_update_target",
            "fn reserve_desktop_update",
            "fn release_desktop_update",
            "fn restart_after_update",
        ],
    },
    // Helpers the app's own tests use (`crate::perf_tests::…`); only compiled for tests.
    Extract {
        out: "perf_tests.rs",
        source: "perf_tests.rs",
        items: &["fn scratch", "fn add_account", "fn mail"],
        ..NONE
    },
    // The app's regression suite for mail storage, sync and sending (only compiled for
    // tests), whole, its to-do extraction tests included (`todos.rs` is taken above).
    Extract { out: "reliability_tests.rs", source: "reliability_tests.rs", items: &["*"], except: &[] },
];

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let app_src = manifest.join("../../../src-tauri/src");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("shared");
    std::fs::create_dir_all(&out_dir).expect("create $OUT_DIR/shared");
    println!("cargo:rerun-if-changed=build.rs");

    for extract in EXTRACTS {
        let path = app_src.join(extract.source);
        println!("cargo:rerun-if-changed={}", path.display());
        let generated = extract_items(&path, extract);
        let text = format!(
            "// Generated by waftmail-core/build.rs from src-tauri/src/{}. Do not edit; change the original.\n\n{generated}",
            extract.source
        );
        write_if_changed(&out_dir.join(extract.out), &text);
    }
    compile_local_network_probe(&app_src);
    updater_config(&app_src);
}

/// The updater's settings as the desktop has them (`plugins.updater` in src-tauri/tauri.conf.json:
/// the endpoint, the public key, `requireSignedVersion`, the Windows install mode) and the
/// product name its installer files are named after, for src/updater.rs as
/// `WAFT_UPDATER_CONFIG` (one line of JSON).
///
/// The key in the repository is empty, so a local build has no in-app updates, as the desktop's
/// local builds have none. A release build sets it the way the desktop's release workflow does
/// (.github/workflows/release.yml writes `plugins.updater.pubkey` from the
/// `WAFT_UPDATER_PUBLIC_KEY` variable): with `WAFT_UPDATER_PUBLIC_KEY` in the build's
/// environment. Nothing else about the updater can be changed from outside the source.
fn updater_config(app_src: &Path) {
    let path = app_src.join("../tauri.conf.json");
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rerun-if-env-changed=WAFT_UPDATER_PUBLIC_KEY");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("waftmail-core: cannot read {}: {e}", path.display()));
    let conf: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("waftmail-core: cannot parse {}: {e}", path.display()));
    let mut updater = conf["plugins"]["updater"].clone();
    if !updater.is_object() {
        panic!("waftmail-core: {} has no plugins.updater", path.display());
    }
    if let Ok(key) = std::env::var("WAFT_UPDATER_PUBLIC_KEY") {
        if !key.trim().is_empty() {
            // The test overrides (feature `test-updater`) can point the updater anywhere; a
            // build that carries the release key must not have them.
            if std::env::var_os("CARGO_FEATURE_TEST_UPDATER").is_some() {
                panic!("waftmail-core: the `test-updater` feature cannot be built with WAFT_UPDATER_PUBLIC_KEY");
            }
            updater["pubkey"] = serde_json::Value::String(key.trim().to_owned());
        }
    }
    let config = serde_json::json!({ "productName": conf["productName"], "updater": updater });
    println!("cargo:rustc-env=WAFT_UPDATER_CONFIG={config}");
}

/// `local_network/probe.m`, which `local_network.rs` calls to have macOS or iOS ask for local
/// network access (a NAS holding the WebDAV folder), built as src-tauri/build.rs builds it. The
/// Network framework is linked by name; `@available` is answered by Rust's standard library,
/// which provides the Clang runtime's version check on Apple targets.
fn compile_local_network_probe(app_src: &Path) {
    if !matches!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos" | "ios")) {
        return;
    }
    let probe = app_src.join("local_network/probe.m");
    println!("cargo:rerun-if-changed={}", probe.display());
    cc::Build::new().file(&probe).flag("-fobjc-arc").flag("-fblocks").compile("waft_local_network");
    println!("cargo:rustc-link-lib=framework=Network");
    println!("cargo:rustc-link-lib=framework=Foundation");
}

fn extract_items(path: &Path, extract: &Extract) -> String {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("waftmail-core: cannot read {}: {e}", path.display()));
    let file = syn::parse_file(&text)
        .unwrap_or_else(|e| panic!("waftmail-core: cannot parse {}: {e}", path.display()));
    let missing = |selector: &str| -> ! {
        panic!(
            "waftmail-core: `{selector}` is no longer in src-tauri/src/{}. Update the list in \
             native/crates/waftmail-core/build.rs and the shim that includes it.",
            extract.source
        )
    };
    let mut items = Vec::new();
    for selector in extract.items {
        if *selector == "*" {
            let mut left_out = Vec::new();
            for excluded in extract.except {
                let found = select(&file.items, excluded);
                if found.is_empty() {
                    missing(excluded);
                }
                left_out.extend(found);
            }
            items.extend(file.items.iter().filter(|item| !left_out.contains(*item)).cloned());
            continue;
        }
        let found = select(&file.items, selector);
        if found.is_empty() {
            missing(selector);
        }
        items.extend(found);
    }
    let dir = path.parent().expect("source file has a directory");
    let stem = path.file_stem().and_then(|s| s.to_str()).expect("source file name");
    let crate_root = extract.source == "lib.rs";
    for item in &mut items {
        strip_tauri_command(item);
        anchor_module_path(item, dir, stem);
        if crate_root {
            open_to_crate(item);
        }
    }
    prettyplease::unparse(&syn::File { shebang: None, attrs: Vec::new(), items })
}

fn select(items: &[syn::Item], selector: &str) -> Vec<syn::Item> {
    let (kind, rest) = selector.split_once(' ').expect("selector is `<kind> <name>`");
    match kind {
        "impl" => return select_impl(items, rest),
        "block" => return select_block(items, rest),
        // `use *`: every `use` item (for `except`, when the shim writes its own imports).
        "use" if rest == "*" => return items.iter().filter(|item| matches!(item, syn::Item::Use(_))).cloned().collect(),
        _ => {}
    }
    items
        .iter()
        .filter(|item| {
            let ident = match (kind, item) {
                ("fn", syn::Item::Fn(f)) => &f.sig.ident,
                ("const", syn::Item::Const(c)) => &c.ident,
                ("static", syn::Item::Static(s)) => &s.ident,
                ("type", syn::Item::Type(t)) => &t.ident,
                ("struct", syn::Item::Struct(s)) => &s.ident,
                ("enum", syn::Item::Enum(e)) => &e.ident,
                ("mod", syn::Item::Mod(m)) => &m.ident,
                _ => return false,
            };
            ident == rest
        })
        .cloned()
        .collect()
}

fn select_impl(items: &[syn::Item], rest: &str) -> Vec<syn::Item> {
    let (trait_name, target) = match rest.split_once(" for ") {
        Some((trait_name, target)) => (Some(trait_name), target),
        None => (None, rest),
    };
    let (target, method) = match target.split_once("::") {
        Some((target, method)) => (target, Some(method)),
        None => (target, None),
    };
    let last = |path: &syn::Path| path.segments.last().map(|s| s.ident.to_string());
    items
        .iter()
        .filter_map(|item| {
            let syn::Item::Impl(block) = item else { return None };
            let syn::Type::Path(self_ty) = block.self_ty.as_ref() else { return None };
            if last(&self_ty.path).as_deref() != Some(target) {
                return None;
            }
            let implemented = block.trait_.as_ref().and_then(|(_, path, _)| last(path));
            if implemented.as_deref() != trait_name {
                return None;
            }
            let mut block = block.clone();
            if let Some(method) = method {
                block.items.retain(|member| {
                    matches!(member, syn::ImplItem::Fn(f) if f.sig.ident == method)
                });
                if block.items.is_empty() {
                    return None;
                }
            }
            Some(syn::Item::Impl(block))
        })
        .collect()
}

/// `block <fn> <MARKER> => <signature>`: inside function `<fn>`, the outermost `async` block
/// that mentions the identifier `MARKER`, as the body of a new `pub(crate)` function with
/// `<signature>`. The block's captured variables become its parameters, so they have to be
/// named in the signature as in the original; a rename there stops this build with an
/// "unresolved name" error.
fn select_block(items: &[syn::Item], rest: &str) -> Vec<syn::Item> {
    use syn::visit::Visit;

    let (place, signature) = rest.split_once(" => ").expect("block selector is `<fn> <MARKER> => <signature>`");
    let (function, marker) = place.split_once(' ').expect("block selector names a function and a marker");
    let signature: syn::Signature = syn::parse_str(signature).expect("block selector signature");

    struct Finder<'a> {
        marker: &'a str,
        found: Option<syn::Block>,
    }
    impl<'ast> Visit<'ast> for Finder<'_> {
        fn visit_expr_async(&mut self, block: &'ast syn::ExprAsync) {
            if self.found.is_some() {
                return;
            }
            let tokens = quote_tokens(&block.block);
            if tokens.iter().any(|token| token == self.marker) {
                self.found = Some(block.block.clone());
                return;
            }
            syn::visit::visit_expr_async(self, block);
        }
    }
    fn quote_tokens(block: &syn::Block) -> Vec<String> {
        fn walk(stream: proc_macro2::TokenStream, out: &mut Vec<String>) {
            for tree in stream {
                match tree {
                    proc_macro2::TokenTree::Group(group) => walk(group.stream(), out),
                    proc_macro2::TokenTree::Ident(ident) => out.push(ident.to_string()),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(quote::ToTokens::to_token_stream(block), &mut out);
        out
    }

    let Some(syn::Item::Fn(host)) = items.iter().find(|item| matches!(item, syn::Item::Fn(f) if f.sig.ident == function))
    else {
        return Vec::new();
    };
    let mut finder = Finder { marker, found: None };
    finder.visit_item_fn(host);
    let Some(block) = finder.found else { return Vec::new() };
    vec![syn::Item::Fn(syn::ItemFn {
        attrs: Vec::new(),
        vis: syn::parse_quote!(pub(crate)),
        sig: signature,
        block: Box::new(block),
    })]
}

/// An item of the app's crate root (`lib.rs`) is visible to the whole crate even when it is
/// private, and so are its fields. Taken into a shim module it would not be, so it is given
/// the `pub(crate)` it had in effect.
fn open_to_crate(item: &mut syn::Item) {
    let crate_wide: syn::Visibility = syn::parse_quote!(pub(crate));
    let open = |vis: &mut syn::Visibility| {
        if matches!(vis, syn::Visibility::Inherited) {
            *vis = crate_wide.clone();
        }
    };
    match item {
        syn::Item::Fn(f) => open(&mut f.vis),
        syn::Item::Const(c) => open(&mut c.vis),
        syn::Item::Static(s) => open(&mut s.vis),
        syn::Item::Type(t) => open(&mut t.vis),
        syn::Item::Enum(e) => open(&mut e.vis),
        syn::Item::Struct(s) => {
            open(&mut s.vis);
            s.fields.iter_mut().for_each(|field| open(&mut field.vis));
        }
        _ => {}
    }
}

/// Drops `#[tauri::command]` / `#[tauri::command(async)]`: it registers a function with
/// Tauri's IPC and has no meaning here.
fn strip_tauri_command(item: &mut syn::Item) {
    if let syn::Item::Fn(function) = item {
        function.attrs.retain(|attr| {
            let path = attr.path();
            !(path.segments.len() == 2 && path.segments[0].ident == "tauri" && path.segments[1].ident == "command")
        });
    }
}

/// An out-of-line `mod x;` taken from `<dir>/<stem>.rs` is found from `$OUT_DIR` by an
/// absolute `#[path]`: the original's `#[path = "…"]` relative to `dir`, or `<dir>/<stem>/x.rs`.
fn anchor_module_path(item: &mut syn::Item, dir: &Path, stem: &str) {
    let syn::Item::Mod(module) = item else { return };
    if module.content.is_some() {
        return;
    }
    let mut relative = None;
    module.attrs.retain(|attr| {
        if !attr.path().is_ident("path") {
            return true;
        }
        if let syn::Meta::NameValue(syn::MetaNameValue {
            value: syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(path), .. }),
            ..
        }) = &attr.meta
        {
            relative = Some(dir.join(path.value()));
        }
        false
    });
    let file = relative.unwrap_or_else(|| dir.join(stem).join(format!("{}.rs", module.ident)));
    let file = file.canonicalize().unwrap_or_else(|e| panic!("waftmail-core: module file {}: {e}", file.display()));
    println!("cargo:rerun-if-changed={}", file.display());
    let file = file.to_str().expect("UTF-8 module path").to_owned();
    module.attrs.push(syn::parse_quote!(#[path = #file]));
}

/// Leaves the file alone when nothing changed, so dependants are not rebuilt needlessly.
fn write_if_changed(path: &Path, text: &str) {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return;
    }
    std::fs::write(path, text).unwrap_or_else(|e| panic!("waftmail-core: cannot write {}: {e}", path.display()));
}
