//! run.py validates the test-flavour archive and supplies the ephemeral test signer.
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    time::Duration,
};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::UpdaterExt;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    assert!(cfg!(target_os = "macos"));
    let mut args = std::env::args_os().skip(1);
    let package = PathBuf::from(args.next().expect("test archive"));
    let root = PathBuf::from(args.next().expect("empty test directory"));
    let version = args.next().expect("target version").into_string().unwrap();
    assert!(args.next().is_none());
    let work = std::env::current_dir()?.canonicalize()?;
    assert!(work.file_name().unwrap().to_string_lossy().starts_with("WaftMail-tauri-upgrade."));
    assert!(root.is_absolute() && !root.is_symlink() && !package.is_symlink());
    assert_eq!(root.canonicalize()?, work.join("Apps With Space"));
    assert_eq!(package.canonicalize()?, work.join("Waft Native.app.tar.gz"));
    assert!(fs::read_dir(&root)?.next().is_none());
    let bundle = root.canonicalize()?.join("Waft Native.app");
    fs::create_dir(&bundle)?;
    let contents = bundle.join("Contents");
    fs::create_dir(&contents)?;
    let bin = contents.join("MacOS");
    fs::create_dir(&bin)?;
    let old = bin.join("old-tauri");
    let marker = b"isolated Tauri 0.4.6";
    fs::File::create_new(&old)?.write_all(marker)?;
    let mut bytes = fs::read(package)?;
    let signer = testing::TestSigner::generate();
    let signature = signer.sign(&bytes, "Waft Native.app.tar.gz", Some(&version));
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", listener.local_addr()?);
    let manifest = serde_json::to_vec(&serde_json::json!({
        "version": version, "url": format!("{base}/package"), "signature": signature
    }))?;
    let server = std::thread::spawn(move || -> std::io::Result<()> {
        for attempt in 0..3 {
            let (mut stream, peer) = listener.accept()?;
            assert!(peer.ip().is_loopback());
            stream.set_read_timeout(Some(Duration::from_secs(10)))?;
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let path = if attempt == 0 { "/release" } else { "/package" };
            assert!(line.starts_with(&format!("GET {path} HTTP/")));
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                    break;
                }
            }
            let (mime, data) = if attempt == 0 {
                ("application/json", &manifest)
            } else {
                // Flip one bit in the first download, then restore it for retry.
                bytes[0] ^= 1;
                ("application/octet-stream", &bytes)
            };
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len())?;
            stream.write_all(data)?;
        }
        Ok(())
    });

    let mut context = mock_context(noop_assets());
    context.package_info_mut().version = "0.4.6".parse()?;
    context.config_mut().identifier = "app.waft.native.upgrade-test".into();
    context.config_mut().plugins.0.insert("updater".into(), serde_json::json!({
        "pubkey": signer.public_key(),
        "endpoints": [format!("{base}/release")],
        "dangerousInsecureTransportProtocol": true,
        "requireSignedVersion": true
    }));
    let app = mock_builder().plugin(tauri_plugin_updater::Builder::new().build()).build(context)?;
    let updater = app.updater_builder().executable_path(&old).no_proxy().timeout(Duration::from_secs(30)).build()?;
    let update = tauri::async_runtime::block_on(updater.check())?.expect("new version");
    assert_eq!(update.version, version);
    let install = || tauri::async_runtime::block_on(update.download_and_install(|_, _| {}, || {}));
    let err = install().expect_err("damaged download must fail verification");
    assert!(matches!(err, tauri_plugin_updater::Error::Minisign(_)), "{err:?}");
    assert_eq!(fs::read(&old)?, marker);
    assert!(!contents.join("Info.plist").exists());
    println!("Damaged download rejected by the Tauri updater, previous bundle intact.");
    install()?;
    server.join().expect("local updater server")?;
    assert!(!old.exists());
    assert!(contents.join("Info.plist").is_file());
    assert!(bin.join("waftmail-native").is_file());
    println!("Tauri updater verified and installed GPUI {version} on retry.");
    Ok(())
}
