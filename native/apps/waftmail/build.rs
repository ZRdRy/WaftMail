//! The desktop's AppKit code for src/system, compiled in place as src-tauri/build.rs compiles
//! it: the sign-in notch (`sign_in_notch/notch.m`), the menu bar item's watch and first-time
//! bubble (`menu_bar/item.m`) and the notification centre (`mail_notifications/permission.m`),
//! each with the few functions this client adds (src/system/macos/*.m). Also hands the
//! desktop's version to the About panel.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let desktop = manifest.join("../../../src-tauri");
    let conf = desktop.join("tauri.conf.json");
    println!("cargo:rerun-if-changed={}", conf.display());
    let version = std::fs::read_to_string(&conf)
        .ok()
        .and_then(|text| serde_version(&text))
        .unwrap_or_else(|| "0.0.0".into());
    println!("cargo:rustc-env=WAFT_DESKTOP_VERSION={version}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let src = desktop.join("src");
    let ours = manifest.join("src/system/macos");
    for file in [
        src.join("sign_in_notch/notch.m"),
        src.join("menu_bar/item.m"),
        src.join("mail_notifications/permission.m"),
        ours.join("notch.m"),
        ours.join("shell.m"),
    ] {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    // notch.m and permission.m are included by ours (they add to their statics); item.m is
    // built as it is.
    cc::Build::new()
        .file(ours.join("notch.m"))
        .include(&src)
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .compile("waft_native_notch");
    cc::Build::new().file(src.join("menu_bar/item.m")).flag("-fobjc-arc").flag("-fblocks").compile("waft_native_menu_bar");
    // permission.m still answers macOS 10.14-10.15 with the Alert option, deprecated since 11.
    cc::Build::new()
        .file(ours.join("shell.m"))
        .include(&src)
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .flag("-Wno-deprecated-declarations")
        .compile("waft_native_shell");
    // The date field's calendar, AppKit's NSDatePicker as WebKit shows it (src/datetime_popover.m).
    let picker = manifest.join("src/datetime_popover.m");
    println!("cargo:rerun-if-changed={}", picker.display());
    cc::Build::new().file(&picker).flag("-fobjc-arc").compile("waft_native_date_picker");
    // A text field's menu, as WebKit shows it (src/text_menu.m).
    let text_menu = manifest.join("src/text_menu.m");
    println!("cargo:rerun-if-changed={}", text_menu.display());
    cc::Build::new().file(&text_menu).flag("-fobjc-arc").flag("-fblocks").compile("waft_native_text_menu");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=QuartzCore");
    // As the desktop links it: UserNotifications arrived in 10.14. `@available` is answered
    // by Rust's standard library, which provides Clang's version check on Apple targets.
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,UserNotifications");
}

/// `"version": "…"` in tauri.conf.json.
fn serde_version(text: &str) -> Option<String> {
    let at = text.find("\"version\"")?;
    let rest = &text[at + "\"version\"".len()..];
    let start = rest.find('"')? + 1;
    let end = start + rest[start..].find('"')?;
    Some(rest[start..end].to_owned())
}
