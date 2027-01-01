//! The desktop app's in-app updater, for the native client: what `tauri-plugin-updater` 2.14.1
//! does for the desktop when `useDesktopUpdater.ts` calls its `check`, `download` and
//! `install`, with the desktop's own settings (`plugins.updater` in src-tauri/tauri.conf.json,
//! read by build.rs) and its own activity guard (`desktop_update.rs`, compiled in place, see
//! shim/mod.rs).
//!
//! - [`target`] is `desktop_update_target`: `darwin-aarch64`, `darwin-x86_64` or
//!   `windows-x86_64`, and only with a public key configured (none elsewhere, and none in a
//!   build without a key, which is every local build: the key in the repository is empty).
//! - [`check`] fetches the same `latest.json` (the endpoint on GitHub's releases), reads it as
//!   the plugin does (`version` or `name`, `notes`, `pub_date`, and `platforms` or the single
//!   `url` and `signature` of the server format), compares the versions as semver (an update
//!   only if newer), and picks the entry for `{os}-{arch}-{installer}`, then `{os}-{arch}`.
//! - [`Update::download`] reports each chunk and the length the server gave, then checks the
//!   minisign signature against the configured key; [`Update::verify`] is that check:
//!   base64 key and signature, `minisign-verify` with legacy signatures allowed, then the
//!   version signed in the trusted comment (`requireSignedVersion`) against the one announced.
//! - [`Update::install`] checks the signature again, then on macOS swaps the running `.app` for
//!   the one in the `.app.tar.gz` (in one step where the volume can, with the privileged
//!   fallback of the plugin), and on Windows starts the NSIS installer with the passive flags.
//! - [`reserve`] and [`release`] are `reserve_desktop_update` and `release_desktop_update`;
//!   [`restart_after_update`] is the desktop's restart, which reopens the installed app in front
//!   once this copy has quit.
//!
//! Requests go through the core's shared client (`http::following`, which follows GitHub's
//! redirect to the download), with the plugin's `Accept` headers and time limits.
//!
//! Test builds (the `test-updater` feature, never part of `cargo build`) read four variables
//! that point the updater at a test's own loopback server and files: see [`test`]. Nothing else
//! can change the endpoint or the key of a build.

use std::collections::HashMap;
use std::future::Future;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine;
use serde::{de::Error as _, Deserialize, Deserializer};
use url::Url;

use crate::{Error, Result};

/// How the desktop's Windows installer runs (`plugins.updater.windows.installMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InstallMode {
    BasicUi,
    Quiet,
    #[default]
    Passive,
}

impl InstallMode {
    /// The NSIS installer's own flags: `/P` passive, `/S` silent.
    fn nsis_args(self) -> &'static [&'static str] {
        match self {
            Self::Passive => &["/P"],
            Self::Quiet => &["/S"],
            Self::BasicUi => &[],
        }
    }

    /// `/R`: the installer starts the app again when it is done.
    fn nsis_restart_after_install_args(self) -> &'static [&'static str] {
        match self {
            Self::BasicUi => &[],
            _ => &["/R"],
        }
    }
}

/// The updater's settings (`plugins.updater` in tauri.conf.json, as the plugin reads them).
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// The name the installer files are given (`productName`).
    pub product_name: String,
    /// The minisign public key, base64 of the `.pub` file. Empty: no in-app updates.
    pub pubkey: String,
    pub endpoints: Vec<Url>,
    pub require_signed_version: bool,
    pub allow_downgrades: bool,
    pub dangerous_insecure_transport_protocol: bool,
    pub install_mode: InstallMode,
    pub installer_args: Vec<String>,
}

impl Config {
    /// Reads `{"productName": …, "updater": {…}}` (build.rs `updater_config`).
    pub fn from_json(text: &str) -> Result<Self> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|e| Error::from(e.to_string()))?;
        let updater = &value["updater"];
        let flag = |names: &[&str]| names.iter().any(|name| updater[*name].as_bool() == Some(true));
        let mut endpoints = Vec::new();
        for endpoint in updater["endpoints"].as_array().into_iter().flatten() {
            let text = endpoint.as_str().ok_or("an updater endpoint is not a string")?;
            endpoints.push(Url::parse(text).map_err(|e| Error::from(format!("updater endpoint {text}: {e}")))?);
        }
        let windows = &updater["windows"];
        let install_mode = match windows["installMode"].as_str().or(windows["install-mode"].as_str()) {
            Some("basicUi") => InstallMode::BasicUi,
            Some("quiet") => InstallMode::Quiet,
            Some("passive") | None => InstallMode::Passive,
            Some(other) => return Err(format!("unknown Windows install mode {other}").into()),
        };
        let installer_args = windows["installerArgs"]
            .as_array()
            .or(windows["installer-args"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|arg| arg.as_str().map(str::to_owned))
            .collect();
        Ok(Self {
            product_name: value["productName"].as_str().unwrap_or("Waft").to_owned(),
            pubkey: updater["pubkey"].as_str().unwrap_or_default().to_owned(),
            endpoints,
            require_signed_version: flag(&["requireSignedVersion", "require-signed-version"]),
            allow_downgrades: flag(&["allowDowngrades", "allow-downgrades"]),
            dangerous_insecure_transport_protocol: flag(&[
                "dangerousInsecureTransportProtocol",
                "dangerous-insecure-transport-protocol",
            ]),
            install_mode,
            installer_args,
        })
    }

    /// The plugin's `validate_endpoints`: an endpoint must be `https` unless the settings say
    /// otherwise.
    fn validate_endpoints(&self) -> Result<()> {
        if self.dangerous_insecure_transport_protocol {
            return Ok(());
        }
        match self.endpoints.iter().find(|url| url.scheme() != "https") {
            Some(url) => Err(format!("the updater endpoint {url} does not use https").into()),
            None => Ok(()),
        }
    }
}

/// This build's settings: the desktop's, with the key a release build was given (build.rs).
pub fn config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| {
        #[allow(unused_mut)]
        let mut config = Config::from_json(env!("WAFT_UPDATER_CONFIG")).unwrap_or_else(|e| {
            tracing::error!("updater settings: {e}");
            Config::default()
        });
        #[cfg(feature = "test-updater")]
        test::apply(&mut config);
        config
    })
}

/// `RELEASES_URL`: the releases page next to the manifest the desktop's settings name
/// (`…/releases/latest/download/latest.json` → `…/releases`), where 前往下载 and
/// 更新内容见发布页 go.
pub fn releases_page() -> Option<String> {
    static PAGE: OnceLock<Option<String>> = OnceLock::new();
    PAGE.get_or_init(|| {
        let built = Config::from_json(env!("WAFT_UPDATER_CONFIG")).ok()?;
        releases_page_of(built.endpoints.first()?)
    })
    .clone()
}

/// The project's page (its source, README and issues): the releases page without `/releases`.
pub fn project_page() -> Option<String> {
    releases_page().and_then(|page| page.strip_suffix("/releases").map(str::to_owned))
}

fn releases_page_of(endpoint: &Url) -> Option<String> {
    let text = endpoint.as_str();
    let at = text.find("/releases/")?;
    Some(text[..at + "/releases".len()].to_owned())
}

/// `desktop_update_target` for this computer, whatever the key.
fn desktop_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin-aarch64"),
        ("macos", "x86_64") => Some("darwin-x86_64"),
        ("windows", "x86_64") => Some("windows-x86_64"),
        _ => None,
    }
}

/// `desktop_update_target`: the update target of this computer, if in-app updates are
/// supported here and this build has a public key to check them with.
pub fn target() -> Option<&'static str> {
    desktop_target().filter(|_| !config().pubkey.trim().is_empty())
}

/// `reserve_desktop_update`: holds the update gate for an install. False while a send or an
/// account change runs (the shared code holds `begin_activity` for it); an error when this
/// build has no in-app updates.
pub fn reserve() -> Result<bool> {
    if target().is_none() {
        return Err("当前安装包未配置应用内更新。".into());
    }
    Ok(crate::desktop_update::reserve())
}

/// `release_desktop_update`.
pub fn release() {
    crate::desktop_update::release();
}

/// Whether a send, an account change or a sync holds the update gate now, so that
/// [`reserve`] would refuse. Only reads it.
pub fn activity_running() -> bool {
    crate::desktop_update::activity_running()
}

/// The plugin's `updater_os`.
fn updater_os() -> Option<&'static str> {
    if cfg!(target_os = "linux") {
        Some("linux")
    } else if cfg!(target_os = "macos") {
        Some("darwin")
    } else if cfg!(target_os = "windows") {
        Some("windows")
    } else {
        None
    }
}

/// The plugin's `updater_arch`.
fn updater_arch() -> Option<&'static str> {
    if cfg!(target_arch = "x86") {
        Some("i686")
    } else if cfg!(target_arch = "x86_64") {
        Some("x86_64")
    } else if cfg!(target_arch = "arm") {
        Some("armv7")
    } else if cfg!(target_arch = "aarch64") {
        Some("aarch64")
    } else if cfg!(target_arch = "riscv64") {
        Some("riscv64")
    } else {
        None
    }
}

/// The kind of package this copy was installed from, as the plugin names it in the target it
/// looks up first (`{os}-{arch}-{installer}`): `app` for a Mac app bundle, `nsis` on Windows
/// (Waft's Windows installer); none for a development build.
fn installer() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        crate::desktop_update::bundle_of(&exe).map(|_| "app")
    } else if cfg!(target_os = "windows") {
        Some("nsis")
    } else {
        None
    }
}

/// One platform's package in the manifest.
#[derive(Clone, Debug, Deserialize)]
pub struct Platform {
    #[serde(deserialize_with = "parse_url")]
    pub url: Url,
    pub signature: String,
}

/// The manifest's release (the plugin's `RemoteRelease`), in its static format (`platforms`)
/// or the server format (one `url` and `signature`).
#[derive(Clone, Debug)]
pub struct Release {
    pub version: semver::Version,
    pub notes: Option<String>,
    /// `pub_date`, checked as RFC 3339.
    pub pub_date: Option<String>,
    pub platforms: Platforms,
}

#[derive(Clone, Debug)]
pub enum Platforms {
    /// The server format: the endpoint chose the platform itself.
    Dynamic(Platform),
    /// The static format: every platform, keyed by target.
    Static(HashMap<String, Platform>),
}

impl Release {
    fn platform(&self, target: &str) -> Option<&Platform> {
        match &self.platforms {
            Platforms::Dynamic(platform) => Some(platform),
            Platforms::Static(platforms) => platforms.get(target),
        }
    }
}

impl<'de> Deserialize<'de> for Release {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Inner {
            #[serde(alias = "name", deserialize_with = "parse_version")]
            version: semver::Version,
            notes: Option<String>,
            pub_date: Option<String>,
            platforms: Option<HashMap<String, Platform>>,
            #[serde(default, deserialize_with = "parse_optional_url")]
            url: Option<Url>,
            signature: Option<String>,
        }
        let release = Inner::deserialize(deserializer)?;
        if let Some(date) = &release.pub_date {
            chrono::DateTime::parse_from_rfc3339(date)
                .map_err(|e| D::Error::custom(format!("invalid value for `pub_date`: {e}")))?;
        }
        let platforms = match release.platforms {
            Some(platforms) => Platforms::Static(platforms),
            None => Platforms::Dynamic(Platform {
                url: release.url.ok_or_else(|| D::Error::custom("the `url` field was not set on the updater response"))?,
                signature: release
                    .signature
                    .ok_or_else(|| D::Error::custom("the `signature` field was not set on the updater response"))?,
            }),
        };
        Ok(Release { version: release.version, notes: release.notes, pub_date: release.pub_date, platforms })
    }
}

fn parse_url<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Url, D::Error> {
    Url::parse(&String::deserialize(deserializer)?).map_err(D::Error::custom)
}

fn parse_optional_url<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<Url>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(|text| Url::parse(&text).map_err(D::Error::custom))
        .transpose()
}

fn parse_version<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<semver::Version, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.trim_start_matches('v').parse().map_err(D::Error::custom)
}

/// Reads a manifest as the plugin does.
pub fn parse_manifest(json: serde_json::Value) -> Result<Release> {
    serde_json::from_value(json).map_err(|e| Error::from(e.to_string()))
}

/// The plugin's default comparison: an update only if newer (or only if different, with
/// `allowDowngrades`).
pub fn is_update(current: &semver::Version, offered: &semver::Version, allow_downgrades: bool) -> bool {
    if allow_downgrades {
        offered != current
    } else {
        offered > current
    }
}

/// The targets looked up in a manifest, in order: `{os}-{arch}-{installer}`, then `{os}-{arch}`.
pub fn lookup_targets(os: &str, arch: &str, installer: Option<&str>) -> Vec<String> {
    let mut targets = Vec::new();
    if let Some(installer) = installer {
        targets.push(format!("{os}-{arch}-{installer}"));
    }
    targets.push(format!("{os}-{arch}"));
    targets
}

/// The platform entry for this computer: the first of [`lookup_targets`] the manifest has.
pub fn pick_platform<'a>(release: &'a Release, targets: &[String]) -> Result<&'a Platform> {
    targets
        .iter()
        .find_map(|target| release.platform(target))
        .ok_or_else(|| Error::from(format!("the update has no package for {}", targets.join(" or "))))
}

/// An update the manifest offers (what the plugin's `check` returns to the window).
#[derive(Clone, Debug)]
pub struct Update {
    /// The version it replaces (`currentVersion`).
    pub current_version: String,
    pub version: String,
    /// The manifest's `notes` (`body`).
    pub notes: Option<String>,
    pub date: Option<String>,
    /// The manifest as received (`rawJson`), with its `history`.
    pub raw_json: serde_json::Value,
    pub download_url: Url,
    pub signature: String,
    config: Config,
}

/// What [`Update::install`] did.
#[derive(Debug)]
pub enum Installed {
    /// macOS: the app bundle at this path is now the new version; restart to run it.
    Replaced(PathBuf),
    /// Windows: the installer is running; this copy has to quit at once.
    InstallerStarted,
}

/// The progress of a download: the length of each chunk as it arrives, and the length the
/// server announced (`Content-Length`).
pub type OnChunk = Box<dyn FnMut(usize, Option<u64>) + Send>;

/// `useDesktopUpdater`'s `check({ timeout })`: whether the manifest offers a newer version for
/// this computer. `Ok(None)` when it does not (or the endpoint answers 204).
pub fn check(current_version: &str, timeout: Duration) -> impl Future<Output = Result<Option<Update>>> + Send + 'static {
    let request = Check {
        config: config().clone(),
        current_version: current_version.to_owned(),
        os: updater_os(),
        arch: updater_arch(),
        installer: installer(),
        timeout,
    };
    let task = tauri::async_runtime::spawn(async move { request.run().await });
    async move { task.await.map_err(|e| Error::from(e.to_string()))? }
}

/// One check (`Updater::check`), with everything it depends on spelled out.
#[derive(Clone)]
struct Check {
    config: Config,
    current_version: String,
    os: Option<&'static str>,
    arch: Option<&'static str>,
    installer: Option<&'static str>,
    timeout: Duration,
}

/// The `User-Agent` of the updater's requests.
const USER_AGENT: &str = concat!("Waft/", env!("CARGO_PKG_VERSION"), " (updater)");

/// One of the updater's requests, through the computer's proxy as the desktop app's went. When
/// that proxy can't be reached (its program was closed, the setting stayed on), once more
/// without it: what comes back is checked by its signature either way.
async fn get(url: &Url, accept: &'static str, timeout: Duration) -> Result<reqwest::Result<reqwest::Response>> {
    let around = || crate::net_proxy::may_go_around(url).then(crate::http::following_around_proxy);
    get_with(crate::http::following()?, around, url, accept, timeout).await
}

/// `get` with its two clients: `around` gives the one to use when the first can't connect,
/// `None` when the request must not be tried again.
async fn get_with(
    client: &reqwest::Client,
    around: impl FnOnce() -> Option<std::result::Result<reqwest::Client, String>>,
    url: &Url,
    accept: &'static str,
    timeout: Duration,
) -> Result<reqwest::Result<reqwest::Response>> {
    let send = |client: &reqwest::Client| {
        client
            .get(url.clone())
            .header(reqwest::header::ACCEPT, accept)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .timeout(timeout)
            .send()
    };
    match send(client).await {
        Err(e) if e.is_connect() => match around() {
            Some(without) => {
                tracing::warn!("the updater could not connect through the proxy, trying without: {e}");
                Ok(send(&without?).await)
            }
            None => Ok(Err(e)),
        },
        answer => Ok(answer),
    }
}

impl Check {
    async fn run(self) -> Result<Option<Update>> {
        // Never asks anything without a key to check the answer with.
        if self.config.pubkey.trim().is_empty() {
            return Err("当前安装包未配置应用内更新。".into());
        }
        self.config.validate_endpoints()?;
        if self.config.endpoints.is_empty() {
            return Err("no updater endpoint".into());
        }
        let current: semver::Version = self.current_version.parse().map_err(|e| Error::from(format!("current version: {e}")))?;
        let os = self.os.ok_or("this system has no updates")?;
        let arch = self.arch.ok_or("this architecture has no updates")?;
        let encoded_version = current.to_string().replace('+', "%2B");
        let installer = self.installer.unwrap_or("unknown");

        let mut release = None;
        let mut raw_json = None;
        let mut last_error: Option<Error> = None;
        for endpoint in &self.config.endpoints {
            // {{current_version}}, {{target}}, {{arch}} and {{bundle_type}}, in the path (where
            // the URL encoded the braces) and in the query.
            let url: Url = endpoint
                .to_string()
                .replace("%7B%7Bcurrent_version%7D%7D", &encoded_version)
                .replace("%7B%7Btarget%7D%7D", os)
                .replace("%7B%7Barch%7D%7D", arch)
                .replace("%7B%7Bbundle_type%7D%7D", installer)
                .replace("{{current_version}}", &encoded_version)
                .replace("{{target}}", os)
                .replace("{{arch}}", arch)
                .replace("{{bundle_type}}", installer)
                .parse()
                .map_err(|e: url::ParseError| Error::from(e.to_string()))?;
            let response = get(&url, "application/json", self.timeout).await?;
            match response {
                Ok(response) if response.status().is_success() => {
                    if response.status() == reqwest::StatusCode::NO_CONTENT {
                        return Ok(None);
                    }
                    let json: serde_json::Value = response.json().await.map_err(|e| Error::from(e.to_string()))?;
                    raw_json = Some(json.clone());
                    match parse_manifest(json) {
                        Ok(parsed) => {
                            last_error = None;
                            release = Some(parsed);
                            break;
                        }
                        Err(e) => {
                            tracing::error!("failed to read the update manifest: {e}");
                            last_error = Some(e);
                        }
                    }
                }
                Ok(response) => tracing::error!("the update endpoint answered {}", response.status()),
                Err(e) => {
                    tracing::error!("failed to check for updates: {e}");
                    last_error = Some(Error::from(e.to_string()));
                }
            }
        }
        if let Some(e) = last_error {
            return Err(e);
        }
        let release = release.ok_or("the update endpoint offered no release")?;
        let raw_json = raw_json.unwrap_or_default();
        if !is_update(&current, &release.version, self.config.allow_downgrades) {
            return Ok(None);
        }
        let platform = pick_platform(&release, &lookup_targets(os, arch, self.installer))?.clone();
        Ok(Some(Update {
            current_version: current.to_string(),
            version: release.version.to_string(),
            notes: release.notes,
            date: release.pub_date,
            raw_json,
            download_url: platform.url,
            signature: platform.signature,
            config: self.config,
        }))
    }
}

impl Update {
    /// `samePackage`: whether `next` offers exactly this package for `target` (the same
    /// version, and the same URL and signature in the manifest's `platforms`).
    pub fn same_package(&self, next: &Update, target: &str) -> bool {
        let asset = |update: &Update| {
            let entry = &update.raw_json["platforms"][target];
            (entry["url"].as_str().map(str::to_owned), entry["signature"].as_str().map(str::to_owned))
        };
        let (url, signature) = asset(self);
        let (next_url, next_signature) = asset(next);
        self.version == next.version
            && url.as_deref().is_some_and(|u| !u.is_empty())
            && url == next_url
            && signature.as_deref().is_some_and(|s| !s.is_empty())
            && signature == next_signature
    }

    /// `download({ timeout })`: the package, with `on_chunk` told of every chunk, checked
    /// against the signature before it is returned.
    pub fn download(&self, timeout: Duration, mut on_chunk: OnChunk) -> impl Future<Output = Result<Vec<u8>>> + Send + 'static {
        let update = self.clone();
        let task = tauri::async_runtime::spawn(async move {
            if update.download_url.scheme() != "https" && !update.config.dangerous_insecure_transport_protocol {
                tracing::warn!("the update download URL {} does not use https", update.download_url);
            }
            let response =
                get(&update.download_url, "application/octet-stream", timeout).await?.map_err(|e| Error::from(e.to_string()))?;
            if !response.status().is_success() {
                return Err(Error::from(format!("Download request failed with status: {}", response.status())));
            }
            let content_length: Option<u64> = response
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok());
            let mut response = response;
            let mut buffer = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|e| Error::from(e.to_string()))? {
                on_chunk(chunk.len(), content_length);
                buffer.extend_from_slice(&chunk);
            }
            update.verify(&buffer)?;
            Ok(buffer)
        });
        async move { task.await.map_err(|e| Error::from(e.to_string()))? }
    }

    /// Whether `bytes` are the package this update's signature was made for, with this build's
    /// key and the version it announces.
    pub fn verify(&self, bytes: &[u8]) -> Result<()> {
        verify_signature(bytes, &self.signature, &self.config.pubkey, &self.version, self.config.require_signed_version)
    }

    /// `install()`: checks the bytes again, then puts the new version in place. Blocking (file
    /// work, and on macOS perhaps the administrator's password): run it off the UI thread.
    pub fn install(&self, bytes: &[u8]) -> Result<Installed> {
        self.verify(bytes)?;
        #[cfg(target_os = "macos")]
        {
            let bundle = install_path()?;
            install_app_bundle(bytes, &bundle)?;
            Ok(Installed::Replaced(bundle))
        }
        #[cfg(target_os = "windows")]
        {
            self.install_nsis(bytes)?;
            Ok(Installed::InstallerStarted)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Err("this system has no in-app updates".into())
        }
    }
}

/// The plugin's `verify_signature`.
pub fn verify_signature(
    data: &[u8],
    release_signature: &str,
    pub_key: &str,
    announced_version: &str,
    require_signed_version: bool,
) -> Result<()> {
    let public_key = minisign_verify::PublicKey::decode(&base64_to_string(pub_key)?)
        .map_err(|e| Error::from(format!("the update's public key: {e}")))?;
    let signature = minisign_verify::Signature::decode(&base64_to_string(release_signature)?)
        .map_err(|e| Error::from(format!("the update's signature: {e}")))?;
    public_key
        .verify(data, &signature, true)
        .map_err(|e| Error::from(format!("the update's signature does not match: {e}")))?;
    // Read only now: the global signature checked above covers the trusted comment.
    verify_signed_version(signature.trusted_comment(), announced_version, require_signed_version)
}

/// The version a signature was made for (`version:` in its trusted comment) against the one
/// the manifest announced, compared as semver where both are.
fn verify_signed_version(trusted_comment: &str, announced_version: &str, require_signed_version: bool) -> Result<()> {
    let Some(signed) = trusted_comment.split('\t').find_map(|field| field.strip_prefix("version:")) else {
        return if require_signed_version {
            Err("the update's signature does not name its version".into())
        } else {
            Ok(())
        };
    };
    let matches = match (
        signed.trim_start_matches('v').parse::<semver::Version>(),
        announced_version.trim_start_matches('v').parse::<semver::Version>(),
    ) {
        (Ok(signed), Ok(announced)) => signed == announced,
        _ => signed == announced_version,
    };
    if matches {
        Ok(())
    } else {
        Err(format!("the update was signed for {signed}, not the {announced_version} announced").into())
    }
}

fn base64_to_string(text: &str) -> Result<String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| Error::from(format!("base64: {e}")))?;
    String::from_utf8(bytes).map_err(|_| Error::from("the signature is not UTF-8"))
}

// ------------------------------------------------------------------------------------- macOS

/// Where the update goes: the `.app` this copy runs from. A copy that does not run from an app
/// bundle (a development build) has nowhere to install to.
#[cfg(target_os = "macos")]
fn install_path() -> Result<PathBuf> {
    #[cfg(feature = "test-updater")]
    if let Some(bundle) = test::bundle() {
        return Ok(bundle);
    }
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .map_err(|e| Error::from(e.to_string()))?;
    crate::desktop_update::bundle_of(&exe)
        .map(Path::to_path_buf)
        .ok_or_else(|| Error::from("Waft is not running from an app bundle; nothing to update"))
}

/// The plugin's macOS install: the archive (`Waft.app/…`) is unpacked next to the app, then
/// swapped in for it in one step where the volume allows (`renamex_np` with `RENAME_SWAP`),
/// with two renames and a restore otherwise; without the rights to do it, the same with the
/// administrator's password. The previous app is kept if it could not be put back.
#[cfg(target_os = "macos")]
pub fn install_app_bundle(bytes: &[u8], target: &Path) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let io = |e: std::io::Error| Error::from(e.to_string());

    // The renames only work within one volume: the temporary folders go in the system's
    // temporary folder when it is on the app's volume, next to the app otherwise.
    let app_dev = std::fs::symlink_metadata(target).map_err(io)?.dev();
    let tmp_root = [Some(std::env::temp_dir()), target.parent().map(Path::to_path_buf)]
        .into_iter()
        .flatten()
        .find(|dir| dir.metadata().is_ok_and(|m| m.dev() == app_dev))
        .ok_or("no temporary folder on the app's volume")?;
    let tmp_backup_dir = tempfile::Builder::new().prefix("waft_current_app").tempdir_in(&tmp_root).map_err(io)?;
    let tmp_extract_dir = tempfile::Builder::new().prefix("waft_updated_app").tempdir_in(&tmp_root).map_err(io)?;

    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(std::io::Cursor::new(bytes)));
    for entry in archive.entries().map_err(io)? {
        let mut entry = entry.map_err(io)?;
        // `Waft.app/Contents/…` → `Contents/…`, inside the new bundle's folder.
        let collected: PathBuf = entry.path().map_err(io)?.iter().skip(1).collect();
        let extraction_path = tmp_extract_dir.path().join(&collected);
        if let Some(parent) = extraction_path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        if let Err(err) = entry.unpack(&extraction_path) {
            std::fs::remove_dir_all(tmp_extract_dir.path()).ok();
            return Err(io(err));
        }
    }
    // The folder becomes the installed bundle: readable by everyone, as an app is.
    std::fs::set_permissions(tmp_extract_dir.path(), std::fs::Permissions::from_mode(0o755)).map_err(io)?;

    let backup = tmp_backup_dir.path().join("current_app");
    let moved = match swap_bundle(target, tmp_extract_dir.path()) {
        Err(err) if err.kind() != std::io::ErrorKind::PermissionDenied => replace_bundle(target, tmp_extract_dir.path(), &backup),
        other => other,
    };
    let need_authorization = match moved {
        Ok(()) => false,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => true,
        Err(err) => {
            if let Some(kept) = keep_backup_if_not_restored(target, tmp_backup_dir, &backup, std::env::home_dir().as_deref()) {
                return Err(format!("the update could not be installed ({err}); the previous version is at {}", kept.display()).into());
            }
            std::fs::remove_dir_all(tmp_extract_dir.path()).ok();
            return Err(io(err));
        }
    };
    if need_authorization {
        let script = format!(
            "do shell script {} with administrator privileges",
            applescript_string(&privileged_install_command(target, tmp_extract_dir.path(), &backup))
        );
        let result = std::process::Command::new("/usr/bin/osascript").arg("-e").arg(&script).output();
        let failed = match result {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
            Err(e) => Some(e.to_string()),
        };
        if let Some(err) = failed {
            tracing::error!("failed to move the new app into place: {err}");
            if let Some(kept) = keep_backup_if_not_restored(target, tmp_backup_dir, &backup, std::env::home_dir().as_deref()) {
                return Err(format!("the update could not be installed; the previous version is at {}", kept.display()).into());
            }
            std::fs::remove_dir_all(tmp_extract_dir.path()).ok();
            return Err("Failed to move the new app into place".into());
        }
    }
    // Finder and Launch Services see the bundle as changed.
    let _ = std::process::Command::new("touch").arg(target).status();
    Ok(())
}

/// Exchanges `target` and `staged` in one step, so `target` never stops existing (APFS).
#[cfg(target_os = "macos")]
fn swap_bundle(target: &Path, staged: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let from = CString::new(staged.as_os_str().as_bytes())?;
    let to = CString::new(target.as_os_str().as_bytes())?;
    // SAFETY: both pointers are valid NUL-terminated strings that outlive the call.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Moves `staged` to `target`, keeping what was there in `backup` until the move has worked,
/// and putting it back if it did not.
#[cfg(target_os = "macos")]
fn replace_bundle(target: &Path, staged: &Path, backup: &Path) -> std::io::Result<()> {
    std::fs::rename(target, backup)?;
    if let Err(err) = std::fs::rename(staged, target) {
        let _ = std::fs::rename(backup, target);
        return Err(err);
    }
    Ok(())
}

/// What the privileged install runs: the swap through `renamex_np` (by JavaScript for
/// Automation, as the shell has no command for it), or the moves where the volume cannot swap.
#[cfg(target_os = "macos")]
const SWAP_BUNDLE_JXA: &str = r#"function run(argv) {
  ObjC.import("stdio");
  return $.renamex_np(argv[0], argv[1], 2) === 0 ? "swapped" : "failed";
}"#;

#[cfg(target_os = "macos")]
fn privileged_install_command(target: &Path, staged: &Path, backup: &Path) -> String {
    let swap = sh_quote(Path::new(SWAP_BUNDLE_JXA));
    let target = sh_quote(target);
    let staged = sh_quote(staged);
    let backup = sh_quote(backup);
    format!(
        "case \"$(/usr/bin/osascript -l JavaScript -e {swap} {staged} {target} 2>/dev/null)\" in swapped) rm -rf {staged};; failed) mv -f {target} {backup} && {{ mv -f {staged} {target} || {{ mv -f {backup} {target}; exit 1; }}; }} && rm -rf {backup};; *) exit 1;; esac"
    )
}

#[cfg(target_os = "macos")]
fn sh_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(target_os = "macos")]
fn applescript_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', r"\\").replace('"', "\\\""))
}

/// After a failed install, where the previous app is if it did not make it back to `target`:
/// moved next to it (or to the home folder) as `<name> (previous version).app`, or left where
/// it is, which is then kept.
#[cfg(target_os = "macos")]
fn keep_backup_if_not_restored(
    target: &Path,
    backup_dir: tempfile::TempDir,
    backup: &Path,
    fallback_dir: Option<&Path>,
) -> Option<PathBuf> {
    if std::fs::symlink_metadata(target).is_ok() || std::fs::symlink_metadata(backup).is_err() {
        return None;
    }
    let mut name = target.file_stem().unwrap_or_default().to_os_string();
    name.push(" (previous version)");
    if let Some(extension) = target.extension() {
        name.push(".");
        name.push(extension);
    }
    let kept = [target.parent(), fallback_dir]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(&name))
        .filter(|kept| std::fs::symlink_metadata(kept).is_err())
        .find(|kept| std::fs::rename(backup, kept).is_ok());
    match kept {
        Some(kept) => Some(kept),
        None => {
            let _ = backup_dir.keep();
            Some(backup.to_path_buf())
        }
    }
}

/// `restart_after_update` on macOS: starts the helper that opens the installed app in front
/// once this process has quit. True if it started; the caller then quits. If not, the caller
/// restarts this copy itself.
#[cfg(target_os = "macos")]
pub fn restart_after_update() -> bool {
    #[allow(unused_mut)]
    let mut opener = String::from("/usr/bin/open");
    #[cfg(feature = "test-updater")]
    if let Some(stand_in) = test::opener() {
        opener = stand_in;
    }
    let Ok(bundle) = install_path() else { return false };
    crate::desktop_update::reopen_helper(std::process::id(), &bundle, &opener).spawn().is_ok()
}

// ----------------------------------------------------------------------------------- Windows

/// The arguments the plugin gives the NSIS installer: the install mode's flags, `/UPDATE`,
/// and to start Waft again afterwards `/R` and `/ARGS` with this copy's own arguments; then
/// any `installerArgs` from the settings.
pub fn nsis_parameters(mode: InstallMode, current_args: &[String], installer_args: &[String], restart_after_install: bool) -> String {
    let mut args: Vec<String> = mode.nsis_args().iter().map(|a| a.to_string()).collect();
    args.push("/UPDATE".into());
    if restart_after_install {
        args.extend(mode.nsis_restart_after_install_args().iter().map(|a| a.to_string()));
        args.push("/ARGS".into());
        args.extend(current_args.iter().map(|arg| escape_nsis_arg(arg)));
    }
    args.extend(installer_args.iter().cloned());
    args.join(" ")
}

/// The plugin's `escape_nsis_current_exe_arg`: Windows command-line quoting, with `/` also
/// quoted so NSIS does not take it for one of its own switches.
pub fn escape_nsis_arg(arg: &str) -> String {
    let quote = arg.chars().any(|c| c == ' ' || c == '\t' || c == '/') || arg.is_empty();
    let mut out = String::new();
    if quote {
        out.push('"');
    }
    let mut backslashes = 0usize;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
        } else {
            if c == '"' {
                out.extend(std::iter::repeat_n('\\', backslashes + 1));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    if quote {
        out.extend(std::iter::repeat_n('\\', backslashes));
        out.push('"');
    }
    out
}

/// `MZ`: a Windows program, which the plugin runs as an NSIS installer.
pub fn is_exe(bytes: &[u8]) -> bool {
    bytes.len() > 1 && bytes[0] == 0x4D && bytes[1] == 0x5A
}

#[cfg(target_os = "windows")]
impl Update {
    /// The plugin's Windows install for an NSIS installer: written to a temporary folder of its
    /// own (`Waft-<version>-updater-…\Waft-<version>-installer.exe`), then started through the
    /// shell with [`nsis_parameters`] — asking for elevation when this copy's folder cannot be
    /// written (an install in Program Files, #153).
    fn install_nsis(&self, bytes: &[u8]) -> Result<()> {
        use std::io::Write;
        let io = |e: std::io::Error| Error::from(e.to_string());
        if !is_exe(bytes) {
            return Err("the update is not a Windows installer".into());
        }
        let app = &self.config.product_name;
        let dir = tempfile::Builder::new()
            .prefix(&format!("{app}-{}-updater-", self.version))
            .tempdir()
            .map_err(io)?
            .keep();
        let mut file = tempfile::Builder::new()
            .prefix(&format!("{app}-{}-installer", self.version))
            .suffix(".exe")
            .rand_bytes(0)
            .tempfile_in(dir)
            .map_err(io)?;
        file.write_all(bytes).map_err(io)?;
        // Kept: the installer is still reading itself after this copy has quit.
        let path = file.into_temp_path().keep().map_err(|e| Error::from(e.to_string()))?;
        let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        let parameters = nsis_parameters(self.config.install_mode, &args, &self.config.installer_args, true);
        #[cfg(feature = "test-updater")]
        if let Some(log) = test::launch_log() {
            return std::fs::write(log, format!("{}\n{parameters}\n", path.display())).map_err(io);
        }
        let exe = std::env::current_exe().map_err(io)?;
        let dir = exe.parent().unwrap_or(&exe);
        let (verb, parameters) = installer_start(dir, dir_writable(dir), parameters);
        shell_open(&path, &parameters, verb).map_err(io)
    }
}

/// How the shell starts the installer for the copy in `dir`: `open`, or `runas` to have Windows
/// (UAC) ask for elevation. A currentUser NSIS installer has no elevation manifest, so `open`
/// never asks; an install whose folder this user cannot write (Program Files, after the folder
/// was changed on the first setup) then fails on its first file copy (#153). Elevated with the
/// password of another account, the installer reads that account's registry, which knows nothing
/// of this copy, so it is told the folder: last and unquoted, as NSIS reads `/D=`.
#[cfg(any(target_os = "windows", test))]
fn installer_start(dir: &Path, writable: bool, parameters: String) -> (&'static str, String) {
    if writable {
        ("open", parameters)
    } else {
        ("runas", format!("{parameters} /D={}", dir.display()))
    }
}

/// Whether this user can create a file in `dir`. False for `C:\Program Files\Waft` when the user
/// is not an administrator.
#[cfg(any(target_os = "windows", test))]
fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".waft-update-write-test-{}", std::process::id()));
    let created = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    if created {
        let _ = std::fs::remove_file(&probe);
    }
    created
}

#[cfg(target_os = "windows")]
fn shell_open(file: &Path, parameters: &str, verb: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let verb = wide(std::ffi::OsStr::new(verb));
    let file = wide(file.as_os_str());
    let parameters = wide(std::ffi::OsStr::new(parameters));
    // SAFETY: every pointer is a NUL-terminated UTF-16 string that outlives the call.
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), parameters.as_ptr(), std::ptr::null(), SW_SHOW)
    };
    if result as isize <= 32 {
        return Err(std::io::Error::other(format!("ShellExecuteW failed with code {}", result as isize)));
    }
    Ok(())
}

// ------------------------------------------------------------------------------- test builds

/// Test builds only (`test-updater`): the variables an end-to-end test sets to run the updater
/// against its own loopback server and throwaway files.
///
/// - `WAFT_TEST_UPDATER_ENDPOINT`: the manifest's address (plain http on 127.0.0.1 allowed);
/// - `WAFT_TEST_UPDATER_PUBKEY`: the test's own public key (base64 of the `.pub` file);
/// - `WAFT_TEST_UPDATER_BUNDLE` (macOS): the `.app` to replace, a throwaway one;
/// - `WAFT_TEST_UPDATER_OPENER` (macOS): what the restart helper runs instead of `open`;
/// - `WAFT_TEST_UPDATER_LAUNCH_LOG` (Windows): where the installer's path and arguments are
///   written instead of starting it.
///
/// scripts/ci/check-release-binary.sh recognizes this feature by the `WAFT_TEST_UPDATER_` names.
#[cfg(feature = "test-updater")]
pub mod test {
    use super::Config;
    use std::path::PathBuf;

    fn var(name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|v| !v.trim().is_empty())
    }

    pub(super) fn apply(config: &mut Config) {
        if let Some(endpoint) = var("WAFT_TEST_UPDATER_ENDPOINT").and_then(|e| url::Url::parse(&e).ok()) {
            config.endpoints = vec![endpoint];
            config.dangerous_insecure_transport_protocol = true;
        }
        if let Some(key) = var("WAFT_TEST_UPDATER_PUBKEY") {
            config.pubkey = key;
        }
    }

    #[allow(dead_code)]
    pub(super) fn bundle() -> Option<PathBuf> {
        var("WAFT_TEST_UPDATER_BUNDLE").map(PathBuf::from)
    }

    #[allow(dead_code)]
    pub(super) fn opener() -> Option<String> {
        var("WAFT_TEST_UPDATER_OPENER")
    }

    #[allow(dead_code)]
    pub(super) fn launch_log() -> Option<PathBuf> {
        var("WAFT_TEST_UPDATER_LAUNCH_LOG").map(PathBuf::from)
    }
}

/// Signing for tests: a minisign key pair made for the test run, and signatures in the format
/// `tauri signer sign --app-version` writes (prehashed Ed25519 with a trusted comment naming the
/// file and the version), base64-encoded as the `.sig` files and the manifest carry them.
#[cfg(any(test, feature = "test-updater"))]
pub mod testing {
    use base64::Engine;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    pub struct TestSigner {
        key: Ed25519KeyPair,
        key_id: [u8; 8],
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    impl TestSigner {
        pub fn generate() -> Self {
            let random = ring::rand::SystemRandom::new();
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&random).expect("make a test key");
            let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("read the test key");
            let mut key_id = [0u8; 8];
            ring::rand::SecureRandom::fill(&random, &mut key_id).expect("make a key id");
            Self { key, key_id }
        }

        /// The public key as the updater's settings hold it: base64 of the `.pub` file.
        pub fn public_key(&self) -> String {
            let mut raw = b"Ed".to_vec();
            raw.extend_from_slice(&self.key_id);
            raw.extend_from_slice(self.key.public_key().as_ref());
            let id: String = self.key_id.iter().rev().map(|b| format!("{b:02X}")).collect();
            b64(format!("untrusted comment: minisign public key: {id}\n{}\n", b64(&raw)).as_bytes())
        }

        /// A signature of `data` as the manifest carries it, its trusted comment naming `file`
        /// and, if given, `version`.
        pub fn sign(&self, data: &[u8], file: &str, version: Option<&str>) -> String {
            let mut trusted = format!("timestamp:1790000000\tfile:{file}");
            if let Some(version) = version {
                trusted.push_str(&format!("\tversion:{version}"));
            }
            self.sign_with_comment(data, &trusted)
        }

        /// The same with any trusted comment.
        pub fn sign_with_comment(&self, data: &[u8], trusted: &str) -> String {
            use blake2::Digest;
            let hash = blake2::Blake2b512::digest(data);
            let signature = self.key.sign(&hash);
            let mut first = b"ED".to_vec();
            first.extend_from_slice(&self.key_id);
            first.extend_from_slice(signature.as_ref());
            let mut global = signature.as_ref().to_vec();
            global.extend_from_slice(trusted.as_bytes());
            let global = self.key.sign(&global);
            b64(format!(
                "untrusted comment: signature from tauri secret key\n{}\ntrusted comment: {trusted}\n{}\n",
                b64(&first),
                b64(global.as_ref())
            )
            .as_bytes())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::TestSigner;
    use super::*;
    use serde_json::json;

    // tauri-plugin-updater 2.14.1's own test vector (src/updater.rs `offline_tests`): a throwaway
    // key made with `tauri signer generate` and its signature of the payload `test`, made with
    // `tauri signer sign --app-version 2.0.0`.
    const TAURI_PUBLIC_KEY: &str = "untrusted comment: minisign public key: A49EF4746FA6E6D7\nRWTX5qZvdPSepDGWg2bz8n6ArQnBMwgQK1geVosorcbLzcunD+KJ+cYe";
    const TAURI_SIGNATURE: &str = "untrusted comment: signature from tauri secret key\nRUTX5qZvdPSepPF2zsjvP/L/TQtBLRnWRvaq+4omK1UEugtQp/USrGiI1v762sDy3id3aor7bRC9ETyeot6lMHHrWoZ5hjUM1Qc=\ntrusted comment: timestamp:1791649051\tfile:payload\tversion:2.0.0\nDDq2CLOEl5cQmC2eJRHlnZPVViOZsu1CjpPKQoei4A/XBfkDqGO0B+QMrcrHgEQ5qV3mne75tdFWhJpqUXh9AA==";
    // minisign-verify's public vector for `test`, signed without a version.
    const UNVERSIONED_PUBLIC_KEY: &str = "untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const UNVERSIONED_SIGNATURE: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1633700835\tfile:test\tprehashed\nwLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";

    fn b64(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    /// The manifest the release workflow writes (.github/scripts/prepare-desktop-release.py):
    /// version, notes, history and the three platforms.
    fn manifest(version: &str, signature: &str) -> serde_json::Value {
        json!({
            "version": version,
            "notes": "- 第一项\n- 第二项",
            "history": [{ "version": version, "notes": { "zh": { "new": ["甲"] }, "en": { "new": ["A"] } } }],
            "platforms": {
                "darwin-aarch64": { "url": format!("https://github.com/o/r/releases/download/v{version}/Waft.app.tar.gz"), "signature": signature },
                "darwin-x86_64": { "url": format!("https://github.com/o/r/releases/download/v{version}/Waft_x64.app.tar.gz"), "signature": signature },
                "windows-x86_64": { "url": format!("https://github.com/o/r/releases/download/v{version}/Waft_{version}_x64-setup.exe"), "signature": signature },
            }
        })
    }

    #[test]
    fn the_desktop_settings_are_this_builds() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../../src-tauri/tauri.conf.json")).unwrap();
        let built = config();
        let updater = &conf["plugins"]["updater"];
        assert_eq!(built.endpoints.iter().map(Url::as_str).collect::<Vec<_>>(), updater["endpoints"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect::<Vec<_>>());
        assert_eq!(built.require_signed_version, updater["requireSignedVersion"].as_bool().unwrap());
        assert_eq!(built.install_mode, InstallMode::Passive);
        assert_eq!(built.product_name, conf["productName"].as_str().unwrap());
        assert!(!built.allow_downgrades && !built.dangerous_insecure_transport_protocol);
        // The repository's key is empty: no updates, as the desktop's local builds have none,
        // unless this build was given one.
        if std::env::var("WAFT_UPDATER_PUBLIC_KEY").map_or(true, |k| k.trim().is_empty()) {
            assert_eq!(built.pubkey, updater["pubkey"].as_str().unwrap());
            if updater["pubkey"].as_str().unwrap().trim().is_empty() {
                assert_eq!(target(), None);
                assert!(reserve().is_err());
            }
        }
    }

    #[test]
    fn the_releases_page_is_beside_the_manifest() {
        let endpoint: Url = "https://github.com/owner/repo/releases/latest/download/latest.json".parse().unwrap();
        assert_eq!(releases_page_of(&endpoint).as_deref(), Some("https://github.com/owner/repo/releases"));
        assert_eq!(releases_page_of(&"https://example.invalid/latest.json".parse().unwrap()), None);
        // This build's: the desktop's endpoint, whatever a test points the updater at.
        assert!(releases_page().is_some_and(|page| page.starts_with("https://github.com/") && page.ends_with("/releases")));
    }

    #[test]
    fn a_check_without_a_key_asks_nothing() {
        let check = Check {
            config: Config { pubkey: "  ".into(), endpoints: vec!["https://example.invalid/latest.json".parse().unwrap()], ..Default::default() },
            current_version: "0.1.0".into(),
            os: Some("darwin"),
            arch: Some("aarch64"),
            installer: None,
            timeout: Duration::from_secs(1),
        };
        let error = futures::executor::block_on(check.run()).unwrap_err();
        assert_eq!(error.message(), "当前安装包未配置应用内更新。");
    }

    #[test]
    fn plain_http_endpoints_are_refused_unless_the_settings_allow_them() {
        let mut config = Config { endpoints: vec!["http://example.invalid/latest.json".parse().unwrap()], ..Default::default() };
        assert!(config.validate_endpoints().is_err());
        config.dangerous_insecure_transport_protocol = true;
        assert!(config.validate_endpoints().is_ok());
    }

    #[test]
    fn the_settings_read_as_the_plugin_reads_them() {
        let config = Config::from_json(
            r#"{"productName":"Waft","updater":{"pubkey":"KEY","endpoints":["https://a.example/latest.json"],
                "requireSignedVersion":true,"windows":{"installMode":"quiet","installerArgs":["/D=C:\\Waft"]}}}"#,
        )
        .unwrap();
        assert_eq!(config.pubkey, "KEY");
        assert!(config.require_signed_version);
        assert_eq!(config.install_mode, InstallMode::Quiet);
        assert_eq!(config.installer_args, ["/D=C:\\Waft"]);
        let defaults = Config::from_json(r#"{"updater":{"pubkey":""}}"#).unwrap();
        assert_eq!(defaults.install_mode, InstallMode::Passive);
        assert!(!defaults.require_signed_version);
        assert!(Config::from_json(r#"{"updater":{"pubkey":"","endpoints":["not a url"]}}"#).is_err());
    }

    #[test]
    fn the_release_manifest_reads_as_the_desktop_reads_it() {
        let release = parse_manifest(manifest("0.4.7", "SIG")).unwrap();
        assert_eq!(release.version, semver::Version::new(0, 4, 7));
        assert_eq!(release.notes.as_deref(), Some("- 第一项\n- 第二项"));
        let Platforms::Static(platforms) = &release.platforms else { panic!("static manifest") };
        assert_eq!(platforms.len(), 3);
        assert_eq!(platforms["windows-x86_64"].url.as_str(), "https://github.com/o/r/releases/download/v0.4.7/Waft_0.4.7_x64-setup.exe");

        // `v` before the version, `name` for `version`, a date, and the server format.
        let dynamic = parse_manifest(json!({
            "name": "v1.2.3-beta.1", "pub_date": "2026-12-01T08:00:00Z",
            "url": "https://example.invalid/pkg", "signature": "S"
        }))
        .unwrap();
        assert_eq!(dynamic.version.to_string(), "1.2.3-beta.1");
        assert!(matches!(dynamic.platforms, Platforms::Dynamic(_)));
        assert_eq!(pick_platform(&dynamic, &["anything".into()]).unwrap().signature, "S");

        // What the plugin refuses.
        for broken in [
            json!({ "version": "1.0", "platforms": {} }),
            json!({ "platforms": {} }),
            json!({ "version": "1.0.0" }),
            json!({ "version": "1.0.0", "url": "https://example.invalid/pkg" }),
            json!({ "version": "1.0.0", "pub_date": "yesterday", "platforms": {} }),
            json!({ "version": "1.0.0", "platforms": { "darwin-aarch64": { "url": "not a url", "signature": "S" } } }),
            json!({ "version": "1.0.0", "notes": ["not", "text"], "platforms": {} }),
        ] {
            assert!(parse_manifest(broken.clone()).is_err(), "{broken}");
        }
    }

    #[test]
    fn only_a_newer_version_is_an_update() {
        let v = |s: &str| s.parse::<semver::Version>().unwrap();
        assert!(is_update(&v("0.4.6"), &v("0.4.7"), false));
        assert!(is_update(&v("0.4.9"), &v("0.4.10"), false), "numbers, not text");
        assert!(is_update(&v("0.4.7-beta.2"), &v("0.4.7"), false), "a release is newer than its pre-release");
        assert!(!is_update(&v("0.4.7"), &v("0.4.7"), false));
        assert!(!is_update(&v("0.4.7"), &v("0.4.6"), false));
        assert!(!is_update(&v("1.0.0"), &v("0.9.9"), false));
        // allowDowngrades (off in Waft's settings): anything different.
        assert!(is_update(&v("0.4.7"), &v("0.4.6"), true));
        assert!(!is_update(&v("0.4.7"), &v("0.4.7"), true));
    }

    #[test]
    fn the_package_for_this_computer_is_chosen_by_target() {
        let release = parse_manifest(manifest("0.4.7", "SIG")).unwrap();
        let pick = |os, arch, installer| pick_platform(&release, &lookup_targets(os, arch, installer)).map(|p| p.url.to_string());
        assert!(pick("darwin", "aarch64", Some("app")).unwrap().ends_with("/Waft.app.tar.gz"));
        assert!(pick("darwin", "x86_64", None).unwrap().ends_with("/Waft_x64.app.tar.gz"));
        assert!(pick("windows", "x86_64", Some("nsis")).unwrap().ends_with("_x64-setup.exe"));
        assert!(pick("linux", "x86_64", None).is_err());
        assert!(pick("windows", "aarch64", Some("nsis")).is_err());
        assert_eq!(lookup_targets("darwin", "aarch64", Some("app")), ["darwin-aarch64-app", "darwin-aarch64"]);
        // An entry for the installer kind comes first.
        let mut both = manifest("0.4.7", "SIG");
        both["platforms"]["darwin-aarch64-app"] = json!({ "url": "https://example.invalid/app", "signature": "A" });
        let release = parse_manifest(both).unwrap();
        assert_eq!(pick_platform(&release, &lookup_targets("darwin", "aarch64", Some("app"))).unwrap().signature, "A");
        assert_eq!(pick_platform(&release, &lookup_targets("darwin", "aarch64", None)).unwrap().signature, "SIG");
    }

    #[test]
    fn the_desktop_target_is_none_where_the_desktop_has_none() {
        let expected = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => Some("darwin-aarch64"),
            ("macos", "x86_64") => Some("darwin-x86_64"),
            ("windows", "x86_64") => Some("windows-x86_64"),
            _ => None,
        };
        assert_eq!(desktop_target(), expected);
    }

    #[test]
    fn tauris_own_signature_verifies_and_binds_its_version() {
        let key = b64(TAURI_PUBLIC_KEY);
        let signature = b64(TAURI_SIGNATURE);
        verify_signature(b"test", &signature, &key, "2.0.0", true).unwrap();
        verify_signature(b"test", &signature, &key, "v2.0.0", true).unwrap();
        // Another payload, or the signature offered for another version, is refused.
        assert!(verify_signature(b"tesT", &signature, &key, "2.0.0", true).is_err());
        assert!(verify_signature(b"test", &signature, &key, "2.0.1", true).is_err());
        // A signature without a version only passes where the settings do not ask for one;
        // Waft's ask (requireSignedVersion).
        let unversioned_key = b64(UNVERSIONED_PUBLIC_KEY);
        let unversioned = b64(UNVERSIONED_SIGNATURE);
        verify_signature(b"test", &unversioned, &unversioned_key, "1.0.0", false).unwrap();
        assert!(verify_signature(b"test", &unversioned, &unversioned_key, "1.0.0", true).is_err());
        // The wrong key.
        assert!(verify_signature(b"test", &signature, &unversioned_key, "2.0.0", false).is_err());
    }

    #[test]
    fn a_tampered_package_is_refused() {
        let signer = TestSigner::generate();
        let package: Vec<u8> = (0..50_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let signature = signer.sign(&package, "Waft.app.tar.gz", Some("0.2.0"));
        let key = signer.public_key();
        verify_signature(&package, &signature, &key, "0.2.0", true).unwrap();

        let mut tampered = package.clone();
        tampered[12_345] ^= 0x01;
        assert!(verify_signature(&tampered, &signature, &key, "0.2.0", true).is_err());
        let mut longer = package.clone();
        longer.push(0);
        assert!(verify_signature(&longer, &signature, &key, "0.2.0", true).is_err());
        assert!(verify_signature(&package[..package.len() - 1], &signature, &key, "0.2.0", true).is_err());
        // Signed for another version, or by another key.
        assert!(verify_signature(&package, &signature, &key, "0.3.0", true).is_err());
        assert!(verify_signature(&package, &signature, &TestSigner::generate().public_key(), "0.2.0", true).is_err());
        // A changed trusted comment breaks the global signature.
        let text = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(&signature).unwrap()).unwrap();
        let forged = b64(&text.replace("version:0.2.0", "version:0.3.0"));
        assert!(verify_signature(&package, &forged, &key, "0.3.0", true).is_err());
        // Not base64, or not a signature at all.
        assert!(verify_signature(&package, "%%%", &key, "0.2.0", true).is_err());
        assert!(verify_signature(&package, &b64("hello"), &key, "0.2.0", true).is_err());
        assert!(verify_signature(&package, &signature, "", "0.2.0", true).is_err());
    }

    fn update_for(signer: &TestSigner, version: &str, signature: &str) -> Update {
        let raw_json = manifest(version, signature);
        Update {
            current_version: "0.1.0".into(),
            version: version.into(),
            notes: None,
            date: None,
            download_url: raw_json["platforms"]["darwin-aarch64"]["url"].as_str().unwrap().parse().unwrap(),
            raw_json,
            signature: signature.into(),
            config: Config { pubkey: signer.public_key(), require_signed_version: true, product_name: "Waft".into(), ..Default::default() },
        }
    }

    #[test]
    fn the_same_package_is_the_same_version_url_and_signature() {
        let signer = TestSigner::generate();
        let first = update_for(&signer, "0.2.0", "SIG");
        assert!(first.same_package(&update_for(&signer, "0.2.0", "SIG"), "darwin-aarch64"));
        assert!(!first.same_package(&update_for(&signer, "0.2.0", "OTHER"), "darwin-aarch64"));
        assert!(!first.same_package(&update_for(&signer, "0.2.1", "SIG"), "darwin-aarch64"));
        let mut moved = update_for(&signer, "0.2.0", "SIG");
        moved.raw_json["platforms"]["darwin-aarch64"]["url"] = json!("https://example.invalid/elsewhere");
        assert!(!first.same_package(&moved, "darwin-aarch64"));
        // No entry for the target: never the same.
        assert!(!first.same_package(&update_for(&signer, "0.2.0", "SIG"), "linux-x86_64"));
    }

    /// Answers every request on loopback with `status`, and counts them.
    async fn web_server(status: &'static str) -> (std::net::SocketAddr, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let asked = count.clone();
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = listener.accept().await {
                asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut request = [0; 2048];
                let _ = tcp.read(&mut request).await;
                let _ = tcp.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
            }
        });
        (addr, count)
    }

    #[test]
    fn a_dead_proxy_is_gone_around_once_and_one_that_answers_is_not() {
        use std::sync::atomic::Ordering::SeqCst;
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let (github, reached) = web_server("204 No Content").await;
            let url: Url = format!("http://{github}/latest.json").parse().unwrap();
            let through = |proxy: std::net::SocketAddr| {
                reqwest::Client::builder().proxy(reqwest::Proxy::all(format!("http://{proxy}")).unwrap()).build().unwrap()
            };
            let without = || Some(reqwest::Client::builder().no_proxy().build().map_err(|e| e.to_string()));
            let wait = Duration::from_secs(10);
            let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
            // The computer's proxy isn't running: the update is still found.
            let answer = get_with(&through(dead), without, &url, "*/*", wait).await.unwrap().unwrap();
            assert_eq!((answer.status().as_u16(), reached.load(SeqCst)), (204, 1));
            // A proxy typed in the settings: the person's choice, never gone around.
            let refused = get_with(&through(dead), || None, &url, "*/*", wait).await.unwrap();
            assert!(refused.unwrap_err().is_connect());
            assert_eq!(reached.load(SeqCst), 1);
            // A proxy that answers has the last word.
            let (proxy, asked) = web_server("502 Bad Gateway").await;
            let answer = get_with(&through(proxy), || panic!("it answered"), &url, "*/*", wait).await.unwrap().unwrap();
            assert_eq!((answer.status().as_u16(), asked.load(SeqCst), reached.load(SeqCst)), (502, 1, 1));
        });
    }

    #[test]
    fn install_refuses_bytes_its_signature_was_not_made_for() {
        let signer = TestSigner::generate();
        let package = b"not the package".to_vec();
        let update = update_for(&signer, "0.2.0", &signer.sign(b"the package", "Waft.app.tar.gz", Some("0.2.0")));
        assert!(update.verify(&package).is_err());
        // Refused before anything is touched (no install path is even looked for).
        assert!(update.install(&package).is_err());
    }

    #[test]
    fn the_nsis_installer_gets_the_passive_flags() {
        let args = ["--data-dir".to_string(), r"C:\Users\A B\Waft data".to_string(), "--minimized".to_string()];
        assert_eq!(
            nsis_parameters(InstallMode::Passive, &args, &[], true),
            r#"/P /UPDATE /R /ARGS --data-dir "C:\Users\A B\Waft data" --minimized"#
        );
        assert_eq!(nsis_parameters(InstallMode::Passive, &[], &[], true), "/P /UPDATE /R /ARGS");
        assert_eq!(nsis_parameters(InstallMode::Quiet, &[], &["/NS".into()], true), "/S /UPDATE /R /ARGS /NS");
        assert_eq!(nsis_parameters(InstallMode::BasicUi, &[], &[], true), "/UPDATE /ARGS");
        assert_eq!(nsis_parameters(InstallMode::Passive, &args, &[], false), "/P /UPDATE");
        // Quoting as the plugin quotes: `/` too, an empty argument, quotes and the backslashes
        // before them.
        assert_eq!(escape_nsis_arg("--lang"), "--lang");
        assert_eq!(escape_nsis_arg("a/b"), "\"a/b\"");
        assert_eq!(escape_nsis_arg(""), "\"\"");
        assert_eq!(escape_nsis_arg(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(escape_nsis_arg(r"C:\dir\ x\"), r#""C:\dir\ x\\""#);
        assert_eq!(escape_nsis_arg(r#"a\"b"#), r#"a\\\"b"#);
        assert!(is_exe(b"MZ\x90\0") && !is_exe(b"\x1f\x8b") && !is_exe(b"M"));
    }

    /// #153: an install in a folder this user cannot write (Program Files) is started with
    /// `runas`, so Windows asks for elevation before the installer's first file copy, and with
    /// that folder, which an administrator's own registry doesn't have.
    #[test]
    fn an_installer_for_a_folder_this_user_cannot_write_asks_for_elevation() {
        let start = |writable| installer_start(Path::new(r"C:\Program Files\Waft"), writable, "/P /UPDATE /R /ARGS".into());
        assert_eq!(start(true), ("open", "/P /UPDATE /R /ARGS".to_owned()));
        assert_eq!(start(false), ("runas", r"/P /UPDATE /R /ARGS /D=C:\Program Files\Waft".to_owned()));
    }

    #[test]
    fn a_folder_that_takes_a_file_is_writable_and_stays_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(dir_writable(dir.path()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(!dir_writable(&dir.path().join("missing")));
    }

    /// A throwaway bundle in a folder of its own under the system's temporary folder (never
    /// anything installed): `Waft.app` with an Info.plist and a program file that only says
    /// which version it is. Nothing here is ever started.
    #[cfg(target_os = "macos")]
    struct Throwaway {
        folder: PathBuf,
        bundle: PathBuf,
    }

    #[cfg(target_os = "macos")]
    impl Throwaway {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("waft-update-install-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            let bundle = folder.join("Apps With Space").join("Waft.app");
            write_bundle(&bundle, "0.1.0");
            Self { folder, bundle }
        }

        fn version(&self) -> String {
            std::fs::read_to_string(self.bundle.join("Contents/MacOS/Waft")).unwrap()
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for Throwaway {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    #[cfg(target_os = "macos")]
    fn write_bundle(bundle: &Path, version: &str) {
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::create_dir_all(bundle.join("Contents/Resources")).unwrap();
        std::fs::write(bundle.join("Contents/Info.plist"), format!("<plist><string>{version}</string></plist>")).unwrap();
        std::fs::write(bundle.join("Contents/MacOS/Waft"), version).unwrap();
    }

    /// `Waft.app.tar.gz` as the Tauri bundler makes it: every path under `Waft.app/`.
    #[cfg(target_os = "macos")]
    fn package(version: &str) -> Vec<u8> {
        // A folder of its own for each call: the tests run at the same time.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let staging = std::env::temp_dir().join(format!("waft-update-package-{}-{n}-{version}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        write_bundle(&staging.join("Waft.app"), version);
        std::fs::write(staging.join("Waft.app/Contents/Resources/new-file"), "only in the new version").unwrap();
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
        builder.append_dir_all("Waft.app", staging.join("Waft.app")).unwrap();
        let bytes = builder.into_inner().unwrap().finish().unwrap();
        std::fs::remove_dir_all(&staging).unwrap();
        bytes
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_app_bundle_is_replaced_by_the_one_in_the_package() {
        use std::os::unix::fs::PermissionsExt;
        let app = Throwaway::new("replace");
        std::fs::write(app.bundle.join("Contents/Resources/old-file"), "only in the old version").unwrap();
        install_app_bundle(&package("0.2.0"), &app.bundle).unwrap();
        assert_eq!(app.version(), "0.2.0");
        assert!(app.bundle.join("Contents/Resources/new-file").exists());
        assert!(!app.bundle.join("Contents/Resources/old-file").exists(), "the old bundle is gone, not merged");
        // Readable by every user of the Mac, as an installed app is.
        let mode = std::fs::metadata(&app.bundle).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
        // Nothing left beside it.
        let beside: Vec<String> = std::fs::read_dir(app.bundle.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(beside, ["Waft.app"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_broken_package_leaves_the_installed_app_as_it_was() {
        let app = Throwaway::new("broken");
        let mut broken = package("0.2.0");
        broken.truncate(broken.len() / 2);
        assert!(install_app_bundle(&broken, &app.bundle).is_err());
        assert_eq!(app.version(), "0.1.0");
        assert!(install_app_bundle(b"not gzip at all", &app.bundle).is_err());
        assert_eq!(app.version(), "0.1.0");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_tampered_package_never_reaches_the_installed_app() {
        let app = Throwaway::new("tampered");
        let signer = TestSigner::generate();
        let good = package("0.2.0");
        let signature = signer.sign(&good, "Waft.app.tar.gz", Some("0.2.0"));
        let update = update_for(&signer, "0.2.0", &signature);
        let mut tampered = good.clone();
        let at = tampered.len() / 3;
        tampered[at] ^= 0x40;
        assert!(update.verify(&tampered).is_err());
        assert!(install_app_bundle_checked(&update, &tampered, &app.bundle).is_err());
        assert_eq!(app.version(), "0.1.0");
        install_app_bundle_checked(&update, &good, &app.bundle).unwrap();
        assert_eq!(app.version(), "0.2.0");
    }

    /// `Update::install` with the bundle given, as the e2e test's throwaway bundle is.
    #[cfg(target_os = "macos")]
    fn install_app_bundle_checked(update: &Update, bytes: &[u8], bundle: &Path) -> Result<()> {
        update.verify(bytes)?;
        install_app_bundle(bytes, bundle)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_privileged_install_quotes_every_path() {
        let command = privileged_install_command(Path::new("/A p'p/Waft.app"), Path::new("/t/new"), Path::new("/t/old"));
        assert!(command.contains(r"'/A p'\''p/Waft.app'"));
        assert!(command.starts_with("case \"$(/usr/bin/osascript -l JavaScript -e "));
        assert_eq!(applescript_string(r#"a "b" \c"#), r#""a \"b\" \\c""#);
    }
}
