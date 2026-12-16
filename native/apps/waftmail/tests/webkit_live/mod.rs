//! Measurements in the system WebKit of the machine the tests run on, for the tests that compare
//! interface text with WebKit's (text_wrap_webkit.rs, system_font_language.rs). Fonts and
//! their fallbacks change between macOS versions, so values recorded on one Mac don't hold on
//! another: each page is laid out in a `WKWebView` by scripts/ui-snapshot.swift, built with
//! `swiftc` into target/ when it is missing or older than its source.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The interface's font list for `lang` (index.css, `:lang(zh-Hant)` and `:lang(ja)`).
pub fn font_family(lang: &str) -> &'static str {
    match lang {
        "zh-Hant" => {
            r#"-apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang TC", "Microsoft JhengHei", "Noto Sans CJK TC", "Segoe UI", sans-serif"#
        }
        "ja" => {
            r#"-apple-system, BlinkMacSystemFont, "SF Pro Text", "Hiragino Sans", "Yu Gothic UI", "Noto Sans CJK JP", "Segoe UI", sans-serif"#
        }
        _ => {
            r#"-apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Segoe UI", sans-serif"#
        }
    }
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A page whose `<body>` is `body`, with the interface's `text-autospace: normal` and
/// antialiasing, and a `__measure()` function defined by `measure` (a JavaScript function
/// expression returning JSON text).
pub fn page(style: &str, body: &str, measure: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>\
         html,body{{margin:0;text-autospace:normal;-webkit-font-smoothing:antialiased}}{style}\
         </style></head><body>{body}<script>window.__measure = {measure};\
         window.__waftReady = true;</script></body></html>"
    )
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// target/ui-snapshot, built from scripts/ui-snapshot.swift when it is missing or older.
fn tool() -> PathBuf {
    let root = workspace();
    let source = root.join("scripts/ui-snapshot.swift");
    let tool = root.join("target/ui-snapshot");
    let modified = |path: &Path| path.metadata().and_then(|m| m.modified()).ok();
    if modified(&tool).is_none() || modified(&tool) < modified(&source) {
        // Built under another name and moved, so tests running at once never run half a file.
        let built = root.join(format!("target/ui-snapshot.{}", std::process::id()));
        let status = Command::new("swiftc")
            .arg("-O")
            .arg(&source)
            .arg("-o")
            .arg(&built)
            .status()
            .expect("swiftc runs (the Xcode command line tools build the WebKit measuring tool)");
        assert!(status.success(), "swiftc could not build {}", source.display());
        std::fs::rename(&built, &tool).expect("the WebKit measuring tool is moved into target/");
    }
    tool
}

/// Lays `html` out in the system `WKWebView` and returns what `window.__measure()` returns
/// (JSON text, which the tool prints as it is).
pub fn measure(name: &str, html: &str) -> serde_json::Value {
    let path = std::env::temp_dir().join(format!("waft-{name}-{}.html", std::process::id()));
    std::fs::write(&path, html).expect("the measuring page is written");
    let output = Command::new(tool())
        .arg(&path)
        .args(["/dev/null", "800", "600", "1"])
        .env("WAFT_UI_EVAL", "window.__measure()")
        .output()
        .expect("the WebKit measuring tool runs");
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json = stdout.lines().find(|line| line.starts_with('[')).unwrap_or_else(|| {
        panic!(
            "WebKit returned no measurement (exit {:?}): {stdout}{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    serde_json::from_str(json).expect("WebKit's measurement is JSON")
}
