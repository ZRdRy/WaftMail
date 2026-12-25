//! One Waft per data directory, as the desktop's single-instance plugin keeps one per user
//! (tauri-plugin-single-instance on Windows and Linux, LaunchServices on the Mac): a second
//! launch hands its wish to the first, which shows its window (not when the launch asked for
//! `--minimized`), and exits.
//!
//! Scoped to the `--data-dir`: the first instance holds a lock on `native-instance.lock` there
//! and listens on a loopback port it writes, with a random token, to `native-instance`. A
//! launch on another data directory never meets it. The sample mailbox (no data directory)
//! is not limited. Older Tauri builds do not participate in this lock.
//!
//! A launch from Explorer's 用 Waft 发送 (send_files.rs) hands over its files instead: a
//! letter with them opens in the first instance.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use super::send_files::SendFiles;
use super::{send, SystemEvent};

const LOCK_FILE: &str = "native-instance.lock";
const ADDRESS_FILE: &str = "native-instance";
/// The longest request read from another launch: a selection of thousands of files fits.
const MAX_REQUEST: u64 = 16 * 1024 * 1024;

/// What a launch wants of the Waft that is already running.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Show,
    /// `--minimized`: nothing, it only makes sure Waft runs.
    Background,
    Send(SendFiles),
}

impl Wish {
    fn encode(&self) -> String {
        match self {
            Wish::Show => "show".into(),
            Wish::Background => "background".into(),
            Wish::Send(files) => format!("send {}", files.encode()),
        }
    }

    fn decode(text: &str) -> Option<Wish> {
        match text {
            "show" => Some(Wish::Show),
            "background" => Some(Wish::Background),
            _ => SendFiles::decode(text.strip_prefix("send ")?).map(Wish::Send),
        }
    }
}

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
pub fn claim(dir: &Path, wish: &Wish) -> io::Result<Claim> {
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(LOCK_FILE))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            if hand_over(dir, wish).is_ok() {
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

/// Tells the first instance what this launch wants.
fn hand_over(dir: &Path, wish: &Wish) -> std::io::Result<()> {
    let started = Instant::now();
    let wish = wish.encode();
    // What this launch may do, the instance it hands over to may do for it: come forward.
    #[cfg(target_os = "windows")]
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
    }
    loop {
        // The first instance may still be starting: its address comes a moment after its lock.
        let attempt = (|| {
            let text = std::fs::read_to_string(dir.join(ADDRESS_FILE))?;
            let (port, token) = text.split_once(' ').ok_or(std::io::ErrorKind::InvalidData)?;
            let port: u16 = port.parse().map_err(|_| std::io::ErrorKind::InvalidData)?;
            let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(2))?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            writeln!(stream, "{} {wish}", token.trim())?;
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
pub fn read_request(line: &str, token: &str) -> Option<Wish> {
    let (given, wish) = line.trim().split_once(' ')?;
    if given != token {
        return None;
    }
    Wish::decode(wish)
}

impl Instance {
    /// Listens for later launches for the rest of the run: each shows the window (as the
    /// desktop's plugin callback does) unless it asked for the background, or opens a letter
    /// with the files it brings.
    pub fn listen(self) {
        let Instance { listener, token } = self;
        if let Err(error) = std::thread::Builder::new()
            .name("waft-single-instance".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut reader = BufReader::new((&stream).take(MAX_REQUEST));
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        continue;
                    }
                    let Some(wish) = read_request(&line, &token) else { continue };
                    let _ = (&stream).write_all(b"ok\n");
                    let asked = match &wish {
                        Wish::Show => "show",
                        Wish::Background => "background",
                        Wish::Send(_) => "send",
                    };
                    eprintln!("[waftmail-native] another launch on this data directory ({asked})");
                    match wish {
                        Wish::Show => send(SystemEvent::Show),
                        Wish::Background => {}
                        Wish::Send(files) => send(SystemEvent::SendFiles(files)),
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
        assert_eq!(read_request("abc show\n", "abc"), Some(Wish::Show));
        assert_eq!(read_request("abc background", "abc"), Some(Wish::Background));
        assert_eq!(read_request("abd show", "abc"), None);
        assert_eq!(read_request("abc quit", "abc"), None);
        assert_eq!(read_request("", "abc"), None);
    }

    #[test]
    fn a_second_claim_on_the_same_folder_is_handed_to_the_first() {
        let dir = std::env::temp_dir().join(format!("waft-single-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let Claim::First { lock, instance: Some(first) } = claim(&dir, &Wish::Show).unwrap() else { panic!("the first claim must win") };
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
        assert!(matches!(claim(&dir, &Wish::Background).unwrap(), Claim::Handed));
        assert_eq!(answered.join().unwrap(), Some(Wish::Background));
        // Another folder is another instance.
        let other = dir.join("other");
        std::fs::create_dir(&other).unwrap();
        assert!(matches!(claim(&other, &Wish::Show).unwrap(), Claim::First { .. }));
        drop(first);
        drop(lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_to_send_are_handed_over_whole() {
        let dir = std::env::temp_dir().join(format!("waft-single-send-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let Claim::First { lock, instance: Some(first) } = claim(&dir, &Wish::Show).unwrap() else { panic!("the first claim must win") };
        let (token, listener) = (first.token.clone(), first.listener.try_clone().unwrap());
        let answered = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(b"ok\n").unwrap();
            read_request(&line, &token)
        });
        let paths = (0..4000).map(|i| dir.join(format!("项目 资料\n{i}.txt"))).collect();
        let wish = Wish::Send(SendFiles { format: crate::compose::SendFormat::SevenZ, paths });
        assert!(matches!(claim(&dir, &wish).unwrap(), Claim::Handed));
        assert_eq!(answered.join().unwrap(), Some(wish));
        drop((first, lock));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_address_publish_does_not_release_the_data_lock() {
        let dir = std::env::temp_dir().join(format!("waft-no-listener-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let partial = dir.join(format!("{ADDRESS_FILE}.partial"));
        std::fs::create_dir(&partial).unwrap();
        let Claim::First { lock, instance: None } = claim(&dir, &Wish::Show).unwrap() else { panic!("expected lock only") };
        std::fs::remove_dir(partial).unwrap();
        let contender = std::fs::OpenOptions::new().write(true).open(dir.join(LOCK_FILE)).unwrap();
        assert!(matches!(contender.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        drop(lock);
        assert!(matches!(claim(&dir, &Wish::Show).unwrap(), Claim::First { instance: Some(_), .. }));
        drop(contender);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_lock_file_error_stops_the_claim() {
        let dir = std::env::temp_dir().join(format!("waft-lock-error-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(LOCK_FILE)).unwrap();
        assert!(claim(&dir, &Wish::Show).is_err());
        assert!(!dir.join(ADDRESS_FILE).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
