//! The in-app update end to end in the native window (`--demo update-e2e`,
//! src/app/updater/e2e.rs), against this test's loopback manifest and download server, signed
//! with a key made here (`waftmail_core::updater::testing`), on a seeded, isolated data
//! directory. Nothing reaches a real release: the test build's updater reads its endpoint and
//! key from WAFT_TEST_UPDATER_*, which only builds with the `test-updater` feature (this
//! test's) read.
//!
//! - The first download is served with one byte changed: the signature check refuses it and
//!   the card offers 重新下载. The signed package is then served and verified.
//! - A WebDAV account sync preview (the core's mock WebDAV server, which keeps its requests
//!   waiting until the test has checked this step) holds the update gate: 重启更新 closes the compose window with its draft saved, then is refused, and
//!   nothing is installed.
//! - Then it installs. macOS: a throwaway `Waft.app` in this test's own folder is swapped for
//!   the one in the package, and after Waft quits the restart helper opens it (a stand-in for
//!   `open` records that). Windows: the installer is written to this test's temporary folder
//!   and its path and passive flags recorded instead of started. Linux: updates are
//!   unsupported and nothing asks the server anything.

#[path = "../../../crates/waftmail-core/tests/support/mock_webdav.rs"]
#[allow(dead_code)]
mod mock_webdav;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mock_webdav::MockWebDav;
use waftmail_core::updater::testing::TestSigner;

const DAV_USER: &str = "update-e2e-user";
const DAV_PASSWORD: &str = "dav-app-password-5e0b";

/// What the app asked the server.
#[derive(Clone, Debug)]
struct Asked {
    path: String,
    accept: String,
    user_agent: String,
}

struct Served {
    manifest: String,
    package: Vec<u8>,
    tampered: Vec<u8>,
    signed: bool,
    asked: Vec<Asked>,
}

/// The release's manifest and download, on 127.0.0.1 (plain HTTP: the test build allows it for
/// its own endpoint only).
struct Server {
    port: u16,
    state: Arc<Mutex<Served>>,
}

impl Server {
    fn start(package: Vec<u8>, tampered: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(Served { manifest: String::new(), package, tampered, signed: false, asked: Vec::new() }));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let state = shared.clone();
                std::thread::spawn(move || serve(stream, &state));
            }
        });
        Server { port, state }
    }

    fn asked(&self) -> Vec<Asked> {
        self.state.lock().unwrap().asked.clone()
    }
}

fn serve(mut stream: TcpStream, state: &Mutex<Served>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let mut accept = String::new();
    let mut user_agent = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.trim_end().split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "accept" => accept = value.trim().to_owned(),
                "user-agent" => user_agent = value.trim().to_owned(),
                _ => {}
            }
        }
    }
    let path = request.split_whitespace().nth(1).unwrap_or_default().to_owned();
    let (status, kind, body, slow) = {
        let mut served = state.lock().unwrap();
        served.asked.push(Asked { path: path.clone(), accept, user_agent });
        if path == "/latest.json" {
            ("200 OK", "application/json", served.manifest.clone().into_bytes(), false)
        } else if path.starts_with("/download/") {
            let body = if served.signed { served.package.clone() } else { served.tampered.clone() };
            ("200 OK", "application/octet-stream", body, true)
        } else {
            ("404 Not Found", "text/plain", b"not found".to_vec(), false)
        }
    };
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    // The download in pieces, so it arrives in several chunks, as from a real server.
    for piece in body.chunks(if slow { 16 * 1024 } else { body.len().max(1) }) {
        if stream.write_all(piece).and_then(|_| stream.flush()).is_err() {
            return;
        }
        if slow {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

/// Bytes that do not compress, so the package is large enough to arrive in pieces.
fn noise(len: usize, mut seed: u64) -> Vec<u8> {
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect()
}

fn write_bundle(bundle: &Path, version: &str) {
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    std::fs::create_dir_all(bundle.join("Contents/Resources")).unwrap();
    std::fs::write(bundle.join("Contents/Info.plist"), format!("<plist><string>{version}</string></plist>")).unwrap();
    std::fs::write(bundle.join("Contents/MacOS/Waft"), version).unwrap();
}

/// `Waft.app.tar.gz` as the release has it: every path under `Waft.app/`.
fn mac_package(root: &Path, version: &str) -> Vec<u8> {
    let staging = root.join("package/Waft.app");
    write_bundle(&staging, version);
    std::fs::write(staging.join("Contents/Resources/payload.bin"), noise(320 * 1024, 0x9e37_79b9_7f4a_7c15)).unwrap();
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    builder.append_dir_all("Waft.app", &staging).unwrap();
    builder.into_inner().unwrap().finish().unwrap()
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn the_update_is_found_verified_held_back_and_installed_like_the_app() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("update-e2e-{}", uuid::Uuid::new_v4()));
    let tmp = root.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let mac = cfg!(target_os = "macos");
    let windows = cfg!(all(target_os = "windows", target_arch = "x86_64"));
    let supported = mac || windows;

    // The next minor version after this build's, with the history of two.
    let current: Vec<u64> = env!("CARGO_PKG_VERSION").split('.').map(|p| p.parse().unwrap()).collect();
    let middle = format!("{}.{}.0", current[0], current[1] + 1);
    let offered = format!("{}.{}.0", current[0], current[1] + 2);
    let signer = TestSigner::generate();
    let (asset, package) = if mac {
        ("Waft.app.tar.gz", mac_package(&root, "new"))
    } else {
        let mut exe = b"MZ".to_vec();
        exe.extend(noise(320 * 1024, 0x2545_f491_4f6c_dd1d));
        ("setup.exe", exe)
    };
    let signature = signer.sign(&package, asset, Some(&offered));
    let mut tampered = package.clone();
    let middle_byte = tampered.len() / 2;
    tampered[middle_byte] ^= 0x20;
    let server = Server::start(package.clone(), tampered);
    let base = format!("http://127.0.0.1:{}", server.port);
    let entry = |name: &str| serde_json::json!({ "url": format!("{base}/download/{name}"), "signature": signature });
    let manifest = serde_json::json!({
        "version": offered,
        "notes": "- 发件箱更可靠。",
        "history": [
            { "version": offered, "notes": { "zh": { "new": ["新的一版。"] }, "en": { "new": ["A new version."] } } },
            { "version": middle, "notes": { "zh": { "fixed": ["上一版。"] }, "en": { "fixed": ["The one before."] } } },
        ],
        "platforms": {
            "darwin-aarch64": entry("Waft.app.tar.gz"),
            "darwin-x86_64": entry("Waft_x64.app.tar.gz"),
            "windows-x86_64": entry(&format!("Waft_{offered}_x64-setup.exe")),
        },
    });
    server.state.lock().unwrap().manifest = manifest.to_string();

    // The installed app the update replaces: a throwaway bundle here, never anything installed.
    let apps = root.join("Apps With Space");
    let bundle = apps.join("Waft.app");
    write_bundle(&bundle, "old");
    let opened = root.join("opened.log");
    let opener = root.join("opener.sh");
    std::fs::write(&opener, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n", opened.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let launch_log = root.join("launch.log");

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let dav = runtime.block_on(MockWebDav::start(DAV_USER, DAV_PASSWORD));
    // The sync's requests wait at the server until the `busy` step has been checked: the
    // preview surely still holds the gate when 重启更新 is pressed (the app waits until it holds
    // it) and the install is tried.
    dav.state().held = true;

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--seed", "--lang", "zh-CN", "--demo", "update-e2e"])
        .env("WAFT_TEST_UPDATER_ENDPOINT", format!("{base}/latest.json"))
        .env("WAFT_TEST_UPDATER_PUBKEY", signer.public_key())
        .env("WAFT_TEST_UPDATER_BUNDLE", &bundle)
        .env("WAFT_TEST_UPDATER_OPENER", &opener)
        .env("WAFT_TEST_UPDATER_LAUNCH_LOG", &launch_log)
        .env("WAFT_UPDATE_E2E_DAV_URL", &dav.url)
        .env("WAFT_UPDATE_E2E_DAV_USER", DAV_USER)
        .env("WAFT_UPDATE_E2E_DAV_PASSWORD", DAV_PASSWORD)
        .env("WAFT_UPDATE_E2E_DAV_FINGERPRINT", &dav.fingerprint)
        // Every temporary file of the run (the unpacked update, the installer) in here.
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the app");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let reader = {
        let (lines, state, dav_state, bundle, launch_log) =
            (lines.clone(), server.state.clone(), dav.state.clone(), bundle.clone(), launch_log.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                lines.lock().unwrap().push(line.clone());
                let Some(step) = line.strip_prefix("[update-e2e] check ") else { continue };
                let asked = state.lock().unwrap().asked.clone();
                let answer = match step {
                    // The manifest asked once (automatic), the changed package downloaded once.
                    "refused" => {
                        let manifests = asked.iter().filter(|a| a.path == "/latest.json").count();
                        let downloads = asked.iter().filter(|a| a.path.starts_with("/download/")).count();
                        if manifests == 1 && downloads == 1 {
                            state.lock().unwrap().signed = true;
                            "ok".to_owned()
                        } else {
                            format!("asked {asked:?}")
                        }
                    }
                    // Refused while the sync ran (its request still waits here): nothing
                    // installed or started. Then the sync may finish.
                    "busy" => {
                        let untouched = std::fs::read_to_string(bundle.join("Contents/MacOS/Waft")).ok().as_deref() == Some("old")
                            && !launch_log.exists();
                        // The preview holds the gate from its start; on a slow runner its first
                        // request can still be on the way here (run 50310703302, Intel). Held
                        // requests never end on their own, so one arriving shows the sync runs.
                        let deadline = Instant::now() + Duration::from_secs(15);
                        while dav_state.lock().unwrap().waiting == 0 && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        let mut dav = dav_state.lock().unwrap();
                        let syncing = dav.waiting > 0;
                        dav.held = false;
                        if !syncing {
                            "the account sync was not running any more".to_owned()
                        } else if untouched {
                            "ok".to_owned()
                        } else {
                            "the update was installed while the sync ran".to_owned()
                        }
                    }
                    "unsupported" => if asked.is_empty() { "ok".to_owned() } else { format!("asked {asked:?}") },
                    other => format!("no such step {other}"),
                };
                if writeln!(stdin, "{answer}").is_err() {
                    break;
                }
            }
        })
    };

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(240) {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let errors = errors.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[update-e2e] PASS"), "{status}: {lines:#?}\n{errors}");

    let asked = server.asked();
    if !supported {
        assert!(asked.is_empty(), "an unsupported system asked {asked:?}");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    // Asked as the desktop's updater asks: the manifest as JSON, the package as bytes, both as
    // this program. The manifest four times: the automatic check, 重新下载, and before each
    // 重启更新 (the update may have been withdrawn).
    let manifests: Vec<&Asked> = asked.iter().filter(|a| a.path == "/latest.json").collect();
    let downloads: Vec<&Asked> = asked.iter().filter(|a| a.path.starts_with("/download/")).collect();
    assert_eq!((manifests.len(), downloads.len()), (4, 2), "{asked:#?}");
    assert!(manifests.iter().all(|a| a.accept == "application/json"), "{asked:#?}");
    assert!(downloads.iter().all(|a| a.accept == "application/octet-stream"), "{asked:#?}");
    assert!(asked.iter().all(|a| a.user_agent.starts_with("Waft/")), "{asked:#?}");
    let expected_asset = if mac {
        if cfg!(target_arch = "aarch64") { "/download/Waft.app.tar.gz" } else { "/download/Waft_x64.app.tar.gz" }
    } else {
        &format!("/download/Waft_{offered}_x64-setup.exe")
    };
    assert!(downloads.iter().all(|a| a.path == expected_asset), "{asked:#?}");

    if mac {
        // The throwaway bundle is the package's now, whole, with nothing left beside it.
        assert_eq!(std::fs::read_to_string(bundle.join("Contents/MacOS/Waft")).unwrap(), "new");
        assert!(bundle.join("Contents/Resources/payload.bin").exists());
        assert_eq!(files_in(&apps), ["Waft.app"]);
        // The unpacked update and the previous app went with their temporary folders.
        assert!(files_in(&tmp).iter().all(|n| !n.starts_with("waft_updated_app") && !n.starts_with("waft_current_app")), "{:?}", files_in(&tmp));
        // The restart helper opened the bundle once Waft had quit. Nothing runs from the stand-in
        // bundle, so it asks a few more times and then starts a new copy (`-n`), as it would if
        // the first attempts started nothing.
        let started = Instant::now();
        let log = loop {
            let log = std::fs::read_to_string(&opened).unwrap_or_default();
            if log.lines().any(|l| l.starts_with("-n ")) || started.elapsed() > Duration::from_secs(30) {
                break log;
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        let first = log.lines().next();
        assert_eq!(first, Some(bundle.to_string_lossy().as_ref()), "{log}");
        assert_eq!(log.lines().last().map(str::to_owned), Some(format!("-n {}", bundle.display())), "{log}");
    } else {
        // The installer, written to this run's temporary folder and started with the passive
        // flags, Waft's own arguments after /ARGS.
        let log = std::fs::read_to_string(&launch_log).expect("the installer was not started");
        let mut log_lines = log.lines();
        let installer = PathBuf::from(log_lines.next().unwrap());
        let parameters = log_lines.next().unwrap_or_default();
        assert!(installer.starts_with(&tmp), "{installer:?}");
        assert_eq!(installer.file_name().unwrap().to_string_lossy(), format!("Waft-{offered}-installer.exe"));
        assert_eq!(std::fs::read(&installer).unwrap(), package);
        assert!(parameters.starts_with("/P /UPDATE /R /ARGS --data-dir "), "{parameters}");
        assert!(parameters.ends_with("--seed --lang zh-CN --demo update-e2e"), "{parameters}");
    }
    drop(runtime);
    let _ = std::fs::remove_dir_all(&root);
}
