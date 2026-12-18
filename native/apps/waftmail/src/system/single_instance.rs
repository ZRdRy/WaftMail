//! One Waft per data directory, as the desktop's single-instance plugin keeps one per user
//! (tauri-plugin-single-instance on Windows and Linux, LaunchServices on the Mac): a second
//! launch hands its wish to the first, which shows its window (not when the launch asked for
//! `--minimized`), and exits.
//!
//! Scoped to the `--data-dir`: the first instance holds a lock on `native-instance.lock` there
//! and listens on a loopback port it writes, with a random token, to `native-instance`. A
//! launch on another data directory never meets it. The sample mailbox (no data directory)
//! is not limited. Older Tauri builds do not participate in this lock.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use super::{send, SystemEvent};

const LOCK_FILE: &str = "native-instance.lock";
const ADDRESS_FILE: &str = "native-instance";

/// The optional handover channel. Losing this channel must never release the data lock.
pub struct Instance {
    listener: TcpListener,
    token: String,
}

/// What a launch found.
pub enum Claim {
    /// This is the first instance.
    First { lock: File, instance: Option<Instance> },
    /// Another instance holds the data directory and was told about this launch.
    Handed,
    /// Another process still owns the directory but could not acknowledge the handover.
    Busy,
}

fn token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The caller checks and resolves the data directory before opening any file here.
pub fn claim(dir: &Path, minimized: bool) -> io::Result<Claim> {
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(LOCK_FILE))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            if hand_over(dir, minimized).is_ok() {
                return Ok(Claim::Handed);
            }
            // The owner might have exited during handover. Starting is safe only
            // after actually acquiring the lock, including on a slow first launch.
            match lock.try_lock() {
                Ok(()) => {}
                Err(std::fs::TryLockError::WouldBlock) => return Ok(Claim::Busy),
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
        Err(std::fs::TryLockError::Error(error)) => return Err(error),
    }
    let instance = publish(dir).inspect_err(|e| eprintln!("Waft launch handover unavailable: {}", e.kind())).ok();
    Ok(Claim::First { lock, instance })
}

fn publish(dir: &Path) -> io::Result<Instance> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
    let address = listener.local_addr()?;
    let token = token();
    // Written whole, then renamed into place: a second launch never reads half of it.
    let partial = dir.join(format!("{ADDRESS_FILE}.partial"));
    std::fs::write(&partial, format!("{} {token}", address.port()))?;
    std::fs::rename(&partial, dir.join(ADDRESS_FILE))?;
    Ok(Instance { listener, token })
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
        let Instance { listener, token } = self;
        if let Err(error) = std::thread::Builder::new()
            .name("waft-single-instance".into())
            .spawn(move || {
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
        {
            eprintln!("Waft launch listener unavailable: {}", error.kind());
        }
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
        let dir = std::env::temp_dir().join(format!("waft-single-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let Claim::First { lock, instance: Some(first) } = claim(&dir, false).unwrap() else { panic!("the first claim must win") };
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
        assert!(matches!(claim(&dir, true).unwrap(), Claim::Handed));
        assert_eq!(answered.join().unwrap(), Some(false));
        // Another folder is another instance.
        let other = dir.join("other");
        std::fs::create_dir(&other).unwrap();
        assert!(matches!(claim(&other, false).unwrap(), Claim::First { .. }));
        drop(first);
        drop(lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_address_publish_does_not_release_the_data_lock() {
        let dir = std::env::temp_dir().join(format!("waft-no-listener-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let partial = dir.join(format!("{ADDRESS_FILE}.partial"));
        std::fs::create_dir(&partial).unwrap();
        let Claim::First { lock, instance: None } = claim(&dir, false).unwrap() else { panic!("expected lock only") };
        std::fs::remove_dir(partial).unwrap();
        let contender = std::fs::OpenOptions::new().write(true).open(dir.join(LOCK_FILE)).unwrap();
        assert!(matches!(contender.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        drop(lock);
        assert!(matches!(claim(&dir, false).unwrap(), Claim::First { instance: Some(_), .. }));
        drop(contender);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_lock_file_error_stops_the_claim() {
        let dir = std::env::temp_dir().join(format!("waft-lock-error-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(LOCK_FILE)).unwrap();
        assert!(claim(&dir, false).is_err());
        assert!(!dir.join(ADDRESS_FILE).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
