//! macOS: compiles the print panel (src/macos/print_panel.m) and links PDFKit and AppKit.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-changed=src/macos/print_panel.m");
    cc::Build::new()
        .file("src/macos/print_panel.m")
        .flag("-fobjc-arc")
        .compile("waft_mail_print_panel");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=PDFKit");
}
