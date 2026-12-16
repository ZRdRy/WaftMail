//! Fixed coordinates belong to the macOS 27 engine that recorded them. CI
//! also supplies fresh WebKit references for the running OS in an isolated
//! directory. In that pass use the native default, including on macOS 26.

use std::{fs, path::Path, process::Command};

use serde_json::Value;

pub fn compare(check: impl FnOnce(Option<&Path>)) {
    match std::env::var_os("WAFT_WEBKIT_ACTION_DIR") {
        Some(dir) => {
            let dir = Path::new(&dir);
            assert!(dir.is_absolute() && dir.is_dir(), "missing live WebKit reference directory");
            check(Some(dir));
        }
        None => blitz_dom::with_webkit_27_metrics(|| check(None)),
    }
}

/// Collect the same fitted WKWebView frame and CSS boxes as the image tests.
/// Every invocation uses a distinct output stem so stale files cannot pass.
#[allow(dead_code)] // The selection-only test reads the synthetic mouse recordings instead.
pub fn snapshot(dir: &Path, name: &str, html: &str, width: f32) -> (f32, Vec<Value>) {
    let input = dir.join(format!("{name}.html"));
    let png = dir.join(format!("{name}.png"));
    let boxes = dir.join(format!("{name}.boxes.json"));
    assert!(!boxes.exists() && !png.exists());
    fs::write(&input, html).unwrap();
    let result = Command::new(dir.join("webkit-snapshot"))
        .arg(input)
        .arg(&png)
        .arg(width.to_string())
        .args(["1", "--hidpi", "--fit", "--box-reference"])
        .output()
        .expect("run WebKit snapshot");
    assert!(result.status.success(), "WebKit failed for {name}: {}", result.status);
    assert!(fs::metadata(png).unwrap().len() > 0);
    let size = String::from_utf8(result.stdout).unwrap();
    let mut fields = size.split_whitespace();
    assert_eq!(fields.next().unwrap().parse::<f32>().unwrap(), width);
    let height = fields.next().unwrap().parse::<f32>().unwrap();
    assert!(height.is_finite() && height > 0.);
    let boxes = serde_json::from_slice::<Vec<Value>>(&fs::read(boxes).unwrap()).unwrap();
    assert!(!boxes.is_empty());
    (height, boxes)
}
