//! Prints an HTML file to a PDF, as the reader's 打印 / PDF action does, to look at the result.
//!
//!   cargo run -p waftmail-mail-print --example print-html -- in.html out.pdf [a4|letter|system] [title]

use std::path::Path;
use std::time::Instant;

use waftmail_mail_print::{write_pdf, PageSetup};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: print-html in.html out.pdf [a4|letter|system] [title]");
        std::process::exit(2);
    }
    let html = std::fs::read_to_string(&args[0]).unwrap_or_else(|e| panic!("{}: {e}", args[0]));
    let setup = match args.get(2).map(String::as_str) {
        None | Some("a4") => PageSetup::a4(),
        Some("letter") => PageSetup::letter(),
        Some("system") => PageSetup::system(),
        Some(other) => panic!("unknown page {other:?}"),
    };
    let title = args.get(3).map(String::as_str).unwrap_or("");
    let started = Instant::now();
    match write_pdf(&html, &setup, title, Path::new(&args[1])) {
        Ok(printed) => println!("{} page(s) at scale {} in {:?}", printed.pages, printed.scale, started.elapsed()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
