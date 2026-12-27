//! Reaching devices on the person's own network, such as a NAS holding the WebDAV folder.
//!
//! From macOS 15, an app needs the person's permission before it connects to a device on the
//! local network; on the iPhone it always does. Waft's connections use BSD sockets, which macOS
//! does not reliably pair with the permission prompt: the connection simply fails, as it does on
//! the iPhone while the prompt is on screen. When a connection that the person started from
//! settings fails on its way to a local address, Waft asks again through the Network framework,
//! which shows the prompt, and waits for the answer so the connection can continue by itself.
//! Background syncs never ask; they report the failure instead.

use std::net::IpAddr;
use std::time::Duration;

#[cfg(any(target_os = "macos", target_os = "ios"))]
use std::sync::{Mutex, OnceLock};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use tauri::{AppHandle, Emitter};

/// Shown when macOS reports that Waft may not reach the local network.
#[cfg(not(target_os = "ios"))]
pub(crate) const DENIED: &str =
    "macOS 未允许 Waft 访问本地网络。请在“隐私与安全性 › 本地网络”中打开 Waft";
#[cfg(target_os = "ios")]
pub(crate) const DENIED: &str =
    "iOS 未允许 Waft 访问本地网络。请在“设置 › 隐私与安全性 › 本地网络”中打开 Waft";
/// Tells the window while Waft waits for the person to answer the macOS prompt.
#[cfg(any(target_os = "macos", target_os = "ios"))]
const WAITING_EVENT: &str = "waftmail://local-network-waiting";
/// How long the first request for a device waits for the person to answer the prompt.
#[cfg(any(target_os = "macos", target_os = "ios"))]
const ANSWER_PATIENCE: Duration = Duration::from_secs(40);
/// Later requests only check: macOS shows its prompt once, and a refusal is changed in settings.
#[cfg(any(target_os = "macos", target_os = "ios"))]
const RECHECK_PATIENCE: Duration = Duration::from_secs(3);
/// How long the probe may take to report anything at all.
#[cfg(any(target_os = "macos", target_os = "ios"))]
const FIRST_REPORT: Duration = Duration::from_secs(6);
#[cfg(any(target_os = "macos", target_os = "ios"))]
const TICK: Duration = Duration::from_millis(150);

/// Whether an address belongs to a home or office network rather than the internet:
/// private IPv4 ranges, link-local addresses and IPv6 unique local addresses.
pub(crate) fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_ip(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
    }
}

/// Bonjour names such as `diskstation.local` always live on the local network.
pub(crate) fn is_local_name(host: &str) -> bool {
    host.trim_end_matches('.')
        .rsplit('.')
        .next()
        .is_some_and(|label| label.eq_ignore_ascii_case("local"))
        && host.contains('.')
}

/// Whether a URL host is on the local network. A name counts when every address it resolves to
/// is local, as with `nas.lan` or a home DNS entry for the NAS.
pub(crate) async fn is_local_host(host: &url::Host<&str>, port: u16) -> bool {
    host_matches(host, port, is_local_ip).await
}

/// Like [`is_local_host`], and also this computer itself. Such devices may use a certificate
/// they made themselves once the person trusts it.
pub(crate) async fn is_home_host(host: &url::Host<&str>, port: u16) -> bool {
    host_matches(host, port, |ip| is_local_ip(ip) || ip.is_loopback()).await
}

async fn host_matches(host: &url::Host<&str>, port: u16, local: impl Fn(IpAddr) -> bool) -> bool {
    match host {
        url::Host::Ipv4(ip) => local(IpAddr::V4(*ip)),
        url::Host::Ipv6(ip) => local(IpAddr::V6(*ip)),
        url::Host::Domain(name) => {
            if is_local_name(name) {
                return true;
            }
            let lookup = tokio::net::lookup_host((*name, port));
            match tokio::time::timeout(Duration::from_secs(3), lookup).await {
                Ok(Ok(addresses)) => {
                    let addresses: Vec<_> = addresses.collect();
                    !addresses.is_empty() && addresses.iter().all(|address| local(address.ip()))
                }
                _ => false,
            }
        }
    }
}

/// What the Network framework reports for a connection to the device.
#[cfg(any(target_os = "macos", target_os = "ios", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Probe {
    Pending,
    Ready,
    Denied,
    Unreachable,
}

#[cfg(any(target_os = "macos", target_os = "ios", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// macOS lets Waft reach the device (perhaps just now, after the person allowed it).
    Allowed,
    /// macOS still refuses after the wait.
    Denied,
    /// The failure has nothing to do with the permission, or the probe could not tell.
    Unknown,
}

/// Follows a probe until macOS answers. Once access is reported denied, the system prompt is
/// probably on screen, so this keeps waiting up to `patience` for the person to allow it. A
/// probe that reports nothing within `first_report` is not about the permission.
#[cfg(any(target_os = "macos", target_os = "ios", test))]
pub(crate) async fn follow(
    mut poll: impl FnMut() -> Probe,
    patience: Duration,
    first_report: Duration,
    tick: Duration,
    mut waiting: impl FnMut(bool),
) -> Access {
    let started = tokio::time::Instant::now();
    let mut asked = false;
    let access = loop {
        match poll() {
            Probe::Ready => break Access::Allowed,
            // Denied, then a different failure: the permission is no longer what stops it.
            Probe::Unreachable if asked => break Access::Allowed,
            Probe::Unreachable => break Access::Unknown,
            Probe::Denied if !asked => {
                asked = true;
                waiting(true);
            }
            Probe::Denied | Probe::Pending => {}
        }
        let waited = started.elapsed();
        if asked && waited >= patience {
            break Access::Denied;
        }
        if !asked && waited >= first_report {
            break Access::Unknown;
        }
        tokio::time::sleep(tick).await;
    };
    if asked {
        waiting(false);
    }
    access
}

pub(crate) enum Recovery {
    /// Access was just granted: send the request again.
    Retry,
    Denied,
    /// Not a local network permission problem.
    Other,
}

/// Called when a request that the person started from settings could not connect. If it was
/// heading for a device on the local network, makes sure macOS has asked for permission.
pub(crate) async fn recover(error: &reqwest::Error) -> Recovery {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        if !error.is_connect() {
            return Recovery::Other;
        }
        let Some(url) = error.url() else {
            return Recovery::Other;
        };
        let (Some(host), Some(port)) = (url.host(), url.port_or_known_default()) else {
            return Recovery::Other;
        };
        if !is_local_host(&host, port).await {
            return Recovery::Other;
        }
        let name = match host {
            url::Host::Ipv6(ip) => ip.to_string(),
            other => other.to_string(),
        };
        match system::request(&name, port).await {
            Access::Allowed => Recovery::Retry,
            Access::Denied => Recovery::Denied,
            Access::Unknown => Recovery::Other,
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    {
        let _ = error;
        Recovery::Other
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
static APP: OnceLock<AppHandle> = OnceLock::new();

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) fn setup(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod system {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::{c_char, c_int, c_void, CString};

    extern "C" {
        fn waft_local_network_probe_start(host: *const c_char, port: u16) -> *mut c_void;
        fn waft_local_network_probe_state(probe: *mut c_void) -> c_int;
        fn waft_local_network_probe_finish(probe: *mut c_void);
    }

    /// Devices for which Waft already waited for an answer in this session.
    static ASKED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

    struct Handle(*mut c_void);
    // The native probe keeps its state in an atomic property and is safe to use from any thread.
    unsafe impl Send for Handle {}
    unsafe impl Sync for Handle {}
    impl Handle {
        fn state(&self) -> Probe {
            match unsafe { waft_local_network_probe_state(self.0) } {
                1 => Probe::Ready,
                2 => Probe::Denied,
                3 => Probe::Unreachable,
                _ => Probe::Pending,
            }
        }
    }
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { waft_local_network_probe_finish(self.0) };
        }
    }

    fn notify(waiting: bool) {
        if let Some(app) = APP.get() {
            let _ = app.emit(WAITING_EVENT, waiting);
        }
    }

    pub(super) async fn request(host: &str, port: u16) -> Access {
        let Ok(name) = CString::new(host) else {
            return Access::Unknown;
        };
        let probe = unsafe { waft_local_network_probe_start(name.as_ptr(), port) };
        if probe.is_null() {
            return Access::Unknown;
        }
        let handle = Handle(probe);
        let first = ASKED
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .get_or_insert_with(HashSet::new)
            .insert(format!("{host}:{port}"));
        let patience = if first { ANSWER_PATIENCE } else { RECHECK_PATIENCE };
        let access = follow(
            || handle.state(),
            patience,
            FIRST_REPORT,
            TICK,
            notify,
        )
        .await;
        drop(handle);
        tracing::info!(?access, "asked macOS for local network access");
        access
    }
}

/// Opens Privacy & Security, where the Local Network list lives. macOS offers no link to the
/// list itself.
#[tauri::command]
pub(crate) fn open_local_network_settings(_app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use tauri_plugin_opener::OpenerExt;
        _app.opener()
            .open_url(
                "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension",
                None::<&str>,
            )
            .map_err(|error| error.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    Err("Local network settings are only on macOS".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn home_network_addresses_count_as_local() {
        for local in [
            "192.168.1.10",
            "10.0.0.5",
            "172.20.3.4",
            "169.254.12.1",
            "fd12:3456::1",
            "fe80::1",
            "::ffff:192.168.0.2",
        ] {
            assert!(is_local_ip(local.parse().unwrap()), "{local}");
        }
        for remote in ["8.8.8.8", "127.0.0.1", "::1", "2001:db8::1", "100.64.0.1", "172.32.0.1"] {
            assert!(!is_local_ip(remote.parse().unwrap()), "{remote}");
        }
        assert!(is_local_name("diskstation.local"));
        assert!(is_local_name("DiskStation.LOCAL."));
        assert!(!is_local_name("local"));
        assert!(!is_local_name("nas.localhost"));
        assert!(!is_local_name("dav.jianguoyun.com"));
    }

    #[tokio::test]
    async fn literal_hosts_need_no_lookup() {
        let url = reqwest::Url::parse("https://192.168.1.10:5006/WaftMail/").unwrap();
        assert!(is_local_host(&url.host().unwrap(), 5006).await);
        let url = reqwest::Url::parse("https://[fd00::2]/dav/").unwrap();
        assert!(is_local_host(&url.host().unwrap(), 443).await);
        let url = reqwest::Url::parse("https://8.8.8.8/dav/").unwrap();
        assert!(!is_local_host(&url.host().unwrap(), 443).await);
        let url = reqwest::Url::parse("https://127.0.0.1:5006/dav/").unwrap();
        assert!(!is_local_host(&url.host().unwrap(), 5006).await, "this Mac needs no permission");
        assert!(is_home_host(&url.host().unwrap(), 5006).await);
        let url = reqwest::Url::parse("https://8.8.8.8/dav/").unwrap();
        assert!(!is_home_host(&url.host().unwrap(), 443).await);
    }

    async fn run(states: &[Probe], patience: Duration) -> (Access, Vec<bool>) {
        let script = RefCell::new(states.iter().copied().collect::<std::collections::VecDeque<_>>());
        let last = *states.last().unwrap();
        let mut seen = Vec::new();
        let access = follow(
            || script.borrow_mut().pop_front().unwrap_or(last),
            patience,
            Duration::from_millis(60),
            Duration::from_millis(1),
            |waiting| seen.push(waiting),
        )
        .await;
        (access, seen)
    }

    #[tokio::test]
    async fn waits_for_the_person_and_continues_once_allowed() {
        use Probe::*;
        let (access, seen) = run(&[Pending, Denied, Denied, Pending, Ready], Duration::from_millis(400)).await;
        assert_eq!(access, Access::Allowed);
        assert_eq!(seen, [true, false]);

        let (access, seen) = run(&[Pending, Ready], Duration::from_millis(400)).await;
        assert_eq!(access, Access::Allowed);
        assert!(seen.is_empty(), "no hint when macOS already allows it");
    }

    #[tokio::test]
    async fn a_refusal_or_an_unrelated_failure_ends_the_wait() {
        use Probe::*;
        let (access, seen) = run(&[Denied], Duration::from_millis(30)).await;
        assert_eq!(access, Access::Denied);
        assert_eq!(seen, [true, false]);

        let (access, seen) = run(&[Pending, Unreachable], Duration::from_millis(400)).await;
        assert_eq!(access, Access::Unknown);
        assert!(seen.is_empty());

        let (access, _) = run(&[Pending], Duration::from_millis(400)).await;
        assert_eq!(access, Access::Unknown, "a device that never answers is not a permission problem");

        let (access, seen) = run(&[Denied, Pending, Unreachable], Duration::from_millis(400)).await;
        assert_eq!(access, Access::Allowed, "allowed, then the port refused: retry and report that");
        assert_eq!(seen, [true, false]);
    }
}
