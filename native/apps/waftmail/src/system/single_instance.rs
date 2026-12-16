//! One Waft per data directory, as the desktop's single-instance plugin keeps one per user
//! (tauri-plugin-single-instance on Windows and Linux, LaunchServices on the Mac): a second
//! launch hands its wish to the first, which shows its window (not when the launch asked for
//! `--minimized`), and exits.
//!
//! Scoped to the `--data-dir`: the first instance holds a lock on `native-instance.lock` there
//! and listens on a loopback port it writes, with a random token, to `native-instance`. A
//! launch on another data directory, or the shipping app, never meets it. The sample mailbox
//! (no data directory) is not limited.

use std::fs::File;
use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use super::{send, SystemEvent};

const LOCK_FILE: &str = "native-instance.lock";
const ADDRESS_FILE: &str = "native-instance";

/// The first instance: its lock, its listener and the token a second launch must bring.
pub struct Instance {
    _lock: File,
    listener: TcpListener,
    token: String,
}

/// What a launch found.
pub enum Claim {
    /// This is the first instance.
    First(Instance),
    /// Another instance holds the data directory and was told about this launch.
    Handed,
    /// Neither: run on (no data directory, or the lock could not be read).
    Alone,
}

fn token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Claims `data_dir` for this process, or hands the launch to the process that has it.
pub fn claim(data_dir: Option<&Path>, minimized: bool) -> Claim {
    let Some(dir) = data_dir else { return Claim::Alone };
    // The installed app's folders are refused before anything is created there (main.rs),
    // except this build's own with no `--data-dir` (the production identity's, identity.rs).
    if dir.components().any(|c| c.as_os_str().to_string_lossy().starts_with("app.waftmail"))
        && !crate::identity::is_default_data_dir(dir)
    {
        return Claim::Alone;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return Claim::Alone;
    }
    let Ok(lock) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(LOCK_FILE)) else {
        return Claim::Alone;
    };
    match lock.try_lock() {
        Ok(()) => {
            let Ok(listener) = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))) else { return Claim::Alone };
            let Ok(address) = listener.local_addr() else { return Claim::Alone };
            let token = token();
            // Written whole, then renamed into place: a second launch never reads half of it.
            let partial = dir.join(format!("{ADDRESS_FILE}.partial"));
            if std::fs::write(&partial, format!("{} {token}", address.port())).is_err()
                || std::fs::rename(&partial, dir.join(ADDRESS_FILE)).is_err()
            {
                return Claim::Alone;
            }
            Claim::First(Instance { _lock: lock, listener, token })
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            if hand_over(dir, minimized).is_ok() {
                Claim::Handed
            } else {
                Claim::Alone
            }
        }
        Err(_) => Claim::Alone,
    }
}

/// Tells the first instance about this launch: `show`, or `background` for `--minimized`.
fn hand_over(dir: &Path, minimized: bool) -> std::io::Result<()> {
    let started = Instant::now();
    loop {
        // The first instance may still be starting: its address comes a moment after its lock.
        let attempt = (|| {
            let text = std::fs::read_to_string(dir.join(ADDRESS_FILE))?;
            let (port, token) = text.split_once(' ').ok_or(std::io::ErrorKind::InvalidData)?;
            let port: u16 = port.parse().map_err(|_| std::io::ErrorKind::InvalidData)?;
            let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(2))?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            writeln!(stream, "{} {}", token.trim(), if minimized { "background" } else { "show" })?;
            let mut answer = String::new();
            stream.read_to_string(&mut answer)?;
            if answer.trim() == "ok" {
                Ok(())
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            }
        })();
        match attempt {
            Ok(()) => return Ok(()),
            Err(_) if started.elapsed() < Duration::from_secs(3) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e),
        }
    }
}

/// What a second launch asked for, if its token is right.
pub fn read_request(line: &str, token: &str) -> Option<bool> {
    let (given, wish) = line.trim().split_once(' ')?;
    if given != token {
        return None;
    }
    match wish {
        "show" => Some(true),
        "background" => Some(false),
        _ => None,
    }
}

impl Instance {
    /// Listens for later launches for the rest of the run: each shows the window (as the
    /// desktop's plugin callback does) unless it asked for the background.
    pub fn listen(self) {
        let Instance { _lock, listener, token } = self;
        std::thread::Builder::new()
            .name("waft-single-instance".into())
            .spawn(move || {
                // The lock lives as long as this thread, which is the whole run.
                let _lock = _lock;
                for stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut reader = BufReader::new(&stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        continue;
                    }
                    let Some(show) = read_request(&line, &token) else { continue };
                    let _ = (&stream).write_all(b"ok\n");
                    eprintln!("[waftmail-native] another launch on this data directory ({})", if show { "show" } else { "background" });
                    if show {
                        send(SystemEvent::Show);
                    }
                }
            })
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_token_is_heard() {
        assert_eq!(read_request("abc show\n", "abc"), Some(true));
        assert_eq!(read_request("abc background", "abc"), Some(false));
        assert_eq!(read_request("abd show", "abc"), None);
        assert_eq!(read_request("abc quit", "abc"), None);
        assert_eq!(read_request("", "abc"), None);
    }

    #[test]
    fn a_second_claim_on_the_same_folder_is_handed_to_the_first() {
        let dir = std::env::temp_dir().join(format!("waft-single-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let Claim::First(first) = claim(Some(&dir), false) else { panic!("the first claim must win") };
        let token = first.token.clone();
        let listener = first.listener.try_clone().unwrap();
        // The first instance answers one launch.
        let answered = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let wish = read_request(&line, &token);
            (&stream).write_all(b"ok\n").unwrap();
            wish
        });
        assert!(matches!(claim(Some(&dir), true), Claim::Handed));
        assert_eq!(answered.join().unwrap(), Some(false));
        // Another folder is another instance.
        let other = dir.join("other");
        assert!(matches!(claim(Some(&other), false), Claim::First(_)));
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
