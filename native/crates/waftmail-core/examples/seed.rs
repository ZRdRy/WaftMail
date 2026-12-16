//! Creates a database in a new data directory and fills it with the synthetic sample mailbox:
//!
//!     cargo run -p waftmail-core --example seed -- <data_dir>
//!
//! `<data_dir>` must not hold a database yet, so this can never touch a real mailbox. The
//! result is `<data_dir>/waftmail.sqlite`, readable by `Core::open(<data_dir>)` and by the
//! desktop app.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use waftmail_core::{sample, Core, ThreadQuery, DATABASE_FILE};

fn main() -> ExitCode {
    let Some(data_dir) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: cargo run -p waftmail-core --example seed -- <data_dir>");
        return ExitCode::from(2);
    };
    match run(&data_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("seed: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(data_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if data_dir.join(DATABASE_FILE).exists() {
        return Err(format!(
            "{} already exists; give a new directory",
            data_dir.join(DATABASE_FILE).display()
        )
        .into());
    }
    let native_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (fixture, mail_dir) = sample::fixture_paths(&native_root);
    let core = Core::open(data_dir)?;
    let seeded = sample::seed_ui_fixture(&core, &fixture, &mail_dir)?;

    println!("created {}", core.database_path().display());
    for account in core.list_accounts()? {
        println!("account {} <{}> ({}), {} unread", account.id, account.email, account.provider.as_str(), account.unread_count);
        for folder in core.list_folders(Some(&account.id))? {
            println!("  {:<8} {:<10} {:>3} unread / {:>3}", folder.role, folder.name, folder.unread_count, folder.total_count);
        }
    }
    let inbox = core.list_threads(&ThreadQuery::role("inbox"))?;
    println!("{} conversations from {} fixture threads in the unified inbox:", inbox.len(), seeded.threads.len());
    for thread in &inbox {
        println!(
            "  {}{} {:<26} {:>2} msg  {}",
            if thread.is_unread { "●" } else { " " },
            if thread.is_starred { "★" } else { " " },
            thread.id,
            thread.message_count,
            thread.subject
        );
    }
    Ok(())
}
