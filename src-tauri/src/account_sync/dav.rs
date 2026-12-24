use reqwest::{
    header::{ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_MATCH, IF_NONE_MATCH},
    Client, Method, RequestBuilder, Response, StatusCode, Url,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static DAV_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
/// Clients that accept one trusted device certificate, by fingerprint.
static PINNED_CLIENTS: Mutex<Option<HashMap<String, Client>>> = Mutex::new(None);

use super::crypto::MAX_FILE;
use super::trust;
use crate::local_network::{self, Recovery};

const FILE: &str = "waftmail-accounts.v1.enc";
const CREDENTIAL_FILE: &str = "waftmail-credentials.v1.enc";
const NUTSTORE_HOST: &str = "dav.jianguoyun.com";
const CONNECTION_ERROR: &str = "无法连接 WebDAV，请检查地址和网络";
const WRITE_ERROR: &str = "无法保存 WebDAV 同步文件";
const UNSAFE_WRITES: &str = "WebDAV 服务器不支持安全的条件写入";
/// What a write was for, in the message about the server's answer. The first of each pair is
/// the backup, the second the disposable file `check_writes` tries the server with.
const CREATE: [&str; 2] = ["新建同步文件", "新建测试文件"];
const UPDATE: [&str; 2] = ["更新同步文件", "更新测试文件"];
const UPLOAD: &str = "上传临时文件";
const RENAME: &str = "把临时文件改名";
pub(super) const REMOTE_CHANGED: &str = "WebDAV 上的配置已更新，请重新预览";
/// Apache, and the NAS WebDAV servers built on it, answer a weak ETag until a second has
/// passed since the file's mtime (#113). Read again after that second for the strong one.
#[cfg(not(test))]
const WEAK_ETAG_WAIT: Duration = Duration::from_millis(1_100);
#[cfg(test)]
const WEAK_ETAG_WAIT: Duration = Duration::from_millis(20);
const WEAK_ETAG_REREADS: usize = 2;

pub(super) struct Dav {
    client: Client,
    collection: Url,
    file: Url,
    /// Accepts only the device certificate the person trusted.
    pinned: bool,
    /// The person started this from settings, so macOS may ask for local network access.
    asks: bool,
    /// Writes the disposable file of `check_writes`, not the backup.
    probing: bool,
}

/// A write the server answered with neither success nor "precondition failed". The status says
/// what a NAS or the proxy before it objected to (#113).
fn refused(step: &str, status: StatusCode) -> String {
    format!("{WRITE_ERROR}（{step}时服务器返回 {}）", status.as_u16())
}

/// Which of the conditions a server didn't keep.
fn unsafe_writes(why: &str) -> String {
    format!("{UNSAFE_WRITES}（{why}）")
}

#[derive(PartialEq)]
pub(super) struct RemoteFile {
    pub etag: Option<String>,
    pub blob: Vec<u8>,
}

pub(super) enum ConditionalRead {
    NotModified,
    Fresh(Option<RemoteFile>),
}

pub(super) fn endpoint(raw: &str) -> Result<Url, String> {
    let mut url = Url::parse(raw.trim()).map_err(|_| "WebDAV 地址无效")?;
    if url.scheme() != "https"
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("请输入 HTTPS WebDAV 文件夹地址，用户名和密码单独填写".into());
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| "WebDAV 地址无效")?
            .push("");
    }
    Ok(url)
}

impl Dav {
    pub(super) fn new(collection: Url) -> Result<Self, String> {
        Self::for_file(collection, FILE)
    }

    pub(super) fn credentials(collection: Url) -> Result<Self, String> {
        Self::for_file(collection, CREDENTIAL_FILE)
    }

    fn for_file(collection: Url, file: &str) -> Result<Self, String> {
        let client = DAV_CLIENT
            .get_or_init(|| {
                builder()
                    .build()
                    .map_err(|_| CONNECTION_ERROR.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)?
            .clone();
        let file = collection.join(file).map_err(|_| "WebDAV 地址无效")?;
        Ok(Self {
            client,
            collection,
            file,
            pinned: false,
            asks: false,
            probing: false,
        })
    }

    /// Connects only to the device whose certificate the person trusted, if they trusted one.
    pub(super) fn pinned(mut self, certificate: Option<&str>) -> Result<Self, String> {
        let Some(fingerprint) = certificate else {
            return Ok(self);
        };
        if !trust::is_fingerprint(fingerprint) {
            return Err(CONNECTION_ERROR.into());
        }
        let mut clients = PINNED_CLIENTS.lock().unwrap_or_else(|err| err.into_inner());
        let clients = clients.get_or_insert_with(HashMap::new);
        let client = match clients.get(fingerprint) {
            Some(client) => client.clone(),
            None => {
                let client = builder()
                    .use_preconfigured_tls(trust::pinned_config(fingerprint)?)
                    .build()
                    .map_err(|_| CONNECTION_ERROR)?;
                clients.insert(fingerprint.to_owned(), client.clone());
                client
            }
        };
        self.client = client;
        self.pinned = true;
        Ok(self)
    }

    /// For connections the person starts from settings: a device on the local network may need
    /// macOS to ask for permission first.
    pub(super) fn asking(mut self) -> Self {
        self.asks = true;
        self
    }

    async fn send(
        &self,
        request: RequestBuilder,
        user: &str,
        password: &str,
    ) -> Result<Response, String> {
        let request = request.basic_auth(user, Some(password));
        let retry = request.try_clone();
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => match (self.asks, retry) {
                (true, Some(retry)) => match local_network::recover(&error).await {
                    Recovery::Retry => match retry.send().await {
                        Ok(response) => response,
                        Err(error) => return Err(self.failure(&error).await),
                    },
                    Recovery::Denied => return Err(local_network::DENIED.into()),
                    Recovery::Other => return Err(self.failure(&error).await),
                },
                _ => return Err(self.failure(&error).await),
            },
        };
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                Err("WebDAV 登录失败或没有文件夹权限".into())
            }
            status if status.is_redirection() => {
                Err("WebDAV 地址发生跳转，请填写最终的 HTTPS 文件夹地址".into())
            }
            _ => Ok(response),
        }
    }

    async fn failure(&self, error: &reqwest::Error) -> String {
        if trust::rejected(error) {
            if self.pinned {
                return trust::CHANGED.into();
            }
            if trust::home_device(&self.collection).await {
                return trust::UNTRUSTED.into();
            }
        }
        CONNECTION_ERROR.into()
    }

    pub(super) async fn check_folder(&self, user: &str, password: &str) -> Result<(), String> {
        let request = self
            .client
            .request(
                Method::from_bytes(b"PROPFIND").expect("valid method"),
                self.collection.clone(),
            )
            .header("Depth", "0");
        match self.send(request, user, password).await?.status() {
            StatusCode::MULTI_STATUS => Ok(()),
            StatusCode::NOT_FOUND => Err("WebDAV 文件夹不存在，请先在网盘中创建".into()),
            _ => Err("这个地址未提供可用的 WebDAV 文件夹".into()),
        }
    }

    pub(super) async fn check_writes(&self, user: &str, password: &str) -> Result<(), String> {
        // Test preconditions against a fresh disposable file, never the user's backup.
        let filename = format!("waftmail-check-{}.enc", uuid::Uuid::new_v4());
        let probe = Self {
            client: self.client.clone(),
            collection: self.collection.clone(),
            file: self.collection.join(&filename).map_err(|_| UNSAFE_WRITES)?,
            pinned: self.pinned,
            asks: self.asks,
            probing: true,
        };
        let first = filename.as_bytes();
        let next = format!("{filename}: updated");
        let next = next.as_bytes();
        let result = async {
            if !probe.write(user, password, None, first.to_vec()).await? {
                return Err(unsafe_writes("新文件被当作已存在"));
            }
            let old = probe.verify_write(user, password, first).await?;
            if probe.write(user, password, None, next.to_vec()).await? {
                return Err(unsafe_writes("新建时覆盖了已有文件"));
            }
            if probe.verify_write(user, password, first).await?.etag != old.etag {
                return Err(unsafe_writes("文件没变，ETag 变了"));
            }
            if !probe
                .write(user, password, Some(&old), next.to_vec())
                .await?
            {
                return Err(unsafe_writes("ETag 正确，更新仍被拒绝"));
            }
            let current = probe.verify_write(user, password, next).await?;
            if current.etag == old.etag {
                return Err(unsafe_writes("文件变了，ETag 没变"));
            }
            if probe
                .write(user, password, Some(&old), first.to_vec())
                .await?
            {
                return Err(unsafe_writes("ETag 过期，更新仍被接受"));
            }
            if probe.verify_write(user, password, next).await?.etag != current.etag {
                return Err(unsafe_writes("文件没变，ETag 变了"));
            }
            Ok::<(), String>(())
        }
        .await;
        // A share can permit creating and updating files without granting deletion.
        // Only clean up a file that we can identify as ours.
        if let Ok(Some(file)) = probe.read(user, password).await {
            if file.blob == first || file.blob == next {
                let mut delete = probe.client.delete(probe.file.clone());
                if let Some(tag) = file.etag {
                    delete = delete.header(IF_MATCH, tag);
                }
                let _ = probe.send(delete, user, password).await;
            }
        }
        result
    }

    pub(super) async fn verify_write(
        &self,
        user: &str,
        password: &str,
        written: &[u8],
    ) -> Result<RemoteFile, String> {
        let found = self
            .read(user, password)
            .await?
            .ok_or_else(|| unsafe_writes("写入后读不到文件"))?;
        if found.etag.is_none() {
            return Err(unsafe_writes("服务器没有提供强 ETag"));
        }
        if found.blob != written {
            return Err(REMOTE_CHANGED.into());
        }
        Ok(found)
    }

    pub(super) async fn read(
        &self,
        user: &str,
        password: &str,
    ) -> Result<Option<RemoteFile>, String> {
        match self.read_with_etag(user, password, None).await? {
            ConditionalRead::Fresh(file) => Ok(file),
            ConditionalRead::NotModified => Ok(None),
        }
    }

    pub(super) async fn read_if_changed(
        &self,
        user: &str,
        password: &str,
        cached_etag: &str,
    ) -> Result<ConditionalRead, String> {
        self.read_with_etag(user, password, Some(cached_etag)).await
    }

    async fn read_with_etag(
        &self,
        user: &str,
        password: &str,
        cached_etag: Option<&str>,
    ) -> Result<ConditionalRead, String> {
        let mut weak_rereads = 0;
        loop {
            let mut request = self
                .client
                .get(self.file.clone())
                .header(ACCEPT_ENCODING, "identity")
                .header(CACHE_CONTROL, "no-cache");
            if let Some(tag) = cached_etag {
                request = request.header(IF_NONE_MATCH, tag);
            }
            let mut response = self.send(request, user, password).await?;
            match response.status() {
                StatusCode::NOT_MODIFIED => return Ok(ConditionalRead::NotModified),
                StatusCode::NOT_FOUND => return Ok(ConditionalRead::Fresh(None)),
                StatusCode::OK => {}
                status => {
                    return Err(format!(
                        "无法读取 WebDAV 同步文件（服务器返回 {}）",
                        status.as_u16()
                    ))
                }
            }
            let tag = response
                .headers()
                .get(ETAG)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let etag = tag
                .as_deref()
                .filter(|value| strong_etag(value))
                .map(str::to_owned);
            // Apache, and the NAS WebDAV servers built on it, answer a weak ETag for a second
            // after a file was written (#113). Wait for that second and read the strong one.
            if etag.is_none()
                && tag.as_deref().is_some_and(weak_etag)
                && weak_rereads < WEAK_ETAG_REREADS
            {
                weak_rereads += 1;
                tokio::time::sleep(WEAK_ETAG_WAIT).await;
                continue;
            }
            let too_large = "WebDAV 同步文件超出大小限制";
            if response
                .content_length()
                .is_some_and(|size| size > MAX_FILE as u64)
            {
                return Err(too_large.into());
            }
            let mut blob = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| CONNECTION_ERROR)? {
                if blob.len() + chunk.len() > MAX_FILE {
                    return Err(too_large.into());
                }
                blob.extend_from_slice(&chunk);
            }
            return Ok(ConditionalRead::Fresh(Some(RemoteFile { etag, blob })));
        }
    }

    // False means another writer won.
    pub(super) async fn write(
        &self,
        user: &str,
        password: &str,
        before: Option<&RemoteFile>,
        blob: Vec<u8>,
    ) -> Result<bool, String> {
        if before.is_none() && self.collection.host_str() == Some(NUTSTORE_HOST) {
            return self.create_by_move(user, password, blob).await;
        }
        let request = self
            .client
            .put(self.file.clone())
            .header(CONTENT_TYPE, "application/octet-stream");
        let request = match before {
            Some(previous) => request.header(
                IF_MATCH,
                previous
                    .etag
                    .as_deref()
                    .ok_or("WebDAV 服务器未提供支持安全更新的 ETag")?,
            ),
            None => request.header(IF_NONE_MATCH, "*"),
        };
        match self.send(request.body(blob), user, password)
            .await?
            .status()
        {
            StatusCode::OK | StatusCode::CREATED | StatusCode::NO_CONTENT => Ok(true),
            StatusCode::PRECONDITION_FAILED => Ok(false),
            status => {
                let steps = if before.is_some() { UPDATE } else { CREATE };
                Err(refused(steps[usize::from(self.probing)], status))
            }
        }
    }

    async fn create_by_move(
        &self,
        user: &str,
        password: &str,
        blob: Vec<u8>,
    ) -> Result<bool, String> {
        // Nutstore ignores If-None-Match on PUT. Upload under a unique name
        // so MOVE can create the actual backup without replacing a winner.
        let filename = format!("waftmail-upload-{}.enc", uuid::Uuid::new_v4());
        let staging = self.collection.join(&filename).map_err(|_| WRITE_ERROR)?;
        let upload = self
            .client
            .put(staging.clone())
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(blob);
        let result = async {
            let uploaded = self.send(upload, user, password).await?.status();
            if !matches!(
                uploaded,
                StatusCode::OK | StatusCode::CREATED | StatusCode::NO_CONTENT
            ) {
                return Err(refused(UPLOAD, uploaded));
            }
            let publish = self
                .client
                .request(
                    Method::from_bytes(b"MOVE").expect("valid method"),
                    staging.clone(),
                )
                .header("Destination", self.file.as_str())
                .header("Overwrite", "F");
            let status = self.send(publish, user, password).await?.status();
            match status {
                StatusCode::CREATED | StatusCode::NO_CONTENT => Ok(true),
                StatusCode::PRECONDITION_FAILED => Ok(false),
                StatusCode::CONFLICT if self.read(user, password).await?.is_some() => Ok(false),
                _ => Err(refused(RENAME, status)),
            }
        }
        .await;
        if !matches!(result, Ok(true)) {
            // The move may have succeeded before the response was lost.
            let _ = self.send(self.client.delete(staging), user, password).await;
        }
        result
    }
}

fn builder() -> reqwest::ClientBuilder {
    Client::builder()
        .https_only(!cfg!(test))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .no_gzip()
}

fn strong_etag(value: &str) -> bool {
    // Some services (including Nutstore) use unquoted opaque tokens and compare
    // them verbatim in If-Match. A setup probe verifies conditional behavior.
    let bare_token = !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if bare_token {
        return true;
    }
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .is_some_and(|inner| {
            inner
                .bytes()
                .all(|byte| byte == b'!' || (0x23..=0x7e).contains(&byte))
        })
}

/// A weak tag (RFC 9110) cannot be used in `If-Match`. Only the wait-and-read-again path
/// treats one differently from no tag at all.
fn weak_etag(value: &str) -> bool {
    value.starts_with("W/")
}

#[cfg(test)]
impl Dav {
    pub(super) fn nutstore_fixture(
        mut collection: Url,
        constructor: fn(Url) -> Result<Self, String>,
    ) -> Self {
        let address = collection.socket_addrs(|| None).unwrap()[0];
        collection.set_host(Some(NUTSTORE_HOST)).unwrap();
        let mut dav = constructor(collection).unwrap();
        dav.client = Client::builder()
            .no_proxy()
            .resolve(NUTSTORE_HOST, address)
            .build()
            .unwrap();
        dav
    }
}
