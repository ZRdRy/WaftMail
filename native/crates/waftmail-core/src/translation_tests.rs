//! The translation engines against stand-in services on this computer. No request leaves it:
//!
//! - Google, Microsoft (with a key and without) and DeepL's default addresses are fixed in `translate.rs`. Their host
//!   names resolve, for this test process only, to one HTTPS server on 127.0.0.1 with a
//!   certificate for those names from a certificate authority made for the run (the hook in
//!   `shim/mod.rs`, `http::following`). The desktop's URLs, queries, headers and bodies go out
//!   unchanged and are checked here.
//! - DeepL with a configured address, a custom OpenAI-compatible model and the AI assistant
//!   are pointed at a plain HTTP server on 127.0.0.1 through the same settings the app uses
//!   (`deeplEndpoint`, `customBaseUrl`, the AI settings).
//!
//! The tests share the stand-ins, the credential store (in memory) and the key caches, so
//! they run one at a time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::models::{SaveAiConfigRequest, SaveTranslationConfigRequest, TranslateSegmentsRequest};
use crate::Core;

/// The host names `translate.rs` names, resolved to the HTTPS stand-in.
const FIXED_HOSTS: [&str; 5] = [
    "translate.googleapis.com",
    "api.cognitive.microsofttranslator.com",
    "edge.microsoft.com",
    "api-free.deepl.com",
    "api.deepl.com",
];

/// One request as the stand-in received it.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    /// The Host header.
    host: String,
    /// Path and query.
    target: String,
    /// Header names in lower case.
    headers: HashMap<String, String>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    /// `application/x-www-form-urlencoded` fields, in order.
    fn form(&self) -> Vec<(String, String)> {
        url::form_urlencoded::parse(self.body.as_bytes()).into_owned().collect()
    }

    fn query(&self) -> Vec<(String, String)> {
        let query = self.target.split_once('?').map_or("", |(_, q)| q);
        url::form_urlencoded::parse(query.as_bytes()).into_owned().collect()
    }

    fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }
}

/// Status, content type and body.
type Answer = (u16, &'static str, String);
type Handler = Arc<dyn Fn(&Seen) -> Answer + Send + Sync>;

struct Stand {
    seen: Mutex<Vec<Seen>>,
    handler: Mutex<Option<Handler>>,
    /// `http://127.0.0.1:<port>` of the plain server.
    plain: String,
}

impl Stand {
    fn answer(&self, seen: Seen) -> Answer {
        let handler = self.handler.lock().unwrap().clone();
        self.seen.lock().unwrap().push(seen.clone());
        handler.map_or((404, "text/plain", "no handler".into()), |h| h(&seen))
    }
}

fn stand() -> &'static Stand {
    static STAND: OnceLock<&'static Stand> = OnceLock::new();
    STAND.get_or_init(|| tauri::async_runtime::block_on(start()))
}

async fn start() -> &'static Stand {
    use rcgen::{BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose};
    use tokio_rustls::rustls;

    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.distinguished_name.push(DnType::CommonName, "Waft translation test CA");
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca, ca_key);
    let server_key = KeyPair::generate().unwrap();
    let mut server = CertificateParams::new(FIXED_HOSTS.iter().map(|h| h.to_string()).collect::<Vec<_>>()).unwrap();
    server.distinguished_name.push(DnType::CommonName, FIXED_HOSTS[0]);
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_cert = server.signed_by(&server_key, &issuer).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![server_cert.der().clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(server_key.serialize_der().into()),
        )
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));

    let tls_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tls_addr = tls_listener.local_addr().unwrap();
    let plain_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plain = format!("http://{}", plain_listener.local_addr().unwrap());
    let stand: &'static Stand =
        Box::leak(Box::new(Stand { seen: Mutex::new(Vec::new()), handler: Mutex::new(None), plain }));

    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = tls_listener.accept().await else { return };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                if let Ok(stream) = acceptor.accept(tcp).await {
                    serve(stream, stand).await;
                }
            });
        }
    });
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = plain_listener.accept().await else { return };
            tokio::spawn(serve(tcp, stand));
        }
    });

    // The translation client as `http::following` builds it (a pooled client that follows
    // redirects), resolving the fixed names to the stand-in and trusting only its authority.
    // No proxy (a system proxy would resolve the names itself and reach the real services),
    // and any other name fails to resolve, so nothing can leave this computer.
    let mut client = reqwest::Client::builder()
        .pool_idle_timeout(std::time::Duration::from_secs(30))
        .no_proxy()
        .dns_resolver(Arc::new(NoLookups))
        .tls_built_in_root_certs(false)
        .add_root_certificate(reqwest::Certificate::from_pem(ca_cert.pem().as_bytes()).unwrap());
    for host in FIXED_HOSTS {
        client = client.resolve(host, tls_addr);
    }
    let _ = crate::shim::http::test_routes::CLIENT.set(client.build().unwrap());
    stand
}

/// Resolves nothing: only the names given to `ClientBuilder::resolve` reach an address.
struct NoLookups;

impl reqwest::dns::Resolve for NoLookups {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let name = name.as_str().to_owned();
        Box::pin(async move { Err(format!("{name} is not one of the stand-in's names").into()) })
    }
}

/// Reads one HTTP/1.1 request, answers it and closes the connection.
async fn serve(mut stream: impl AsyncRead + AsyncWrite + Unpin, stand: &'static Stand) {
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        match stream.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or("").split(' ');
    let (method, target) = (request_line.next().unwrap_or("").to_owned(), request_line.next().unwrap_or("").to_owned());
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let length = headers.get("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    while data.len() < head_end + length {
        match stream.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    }
    let body = String::from_utf8_lossy(&data[head_end..(head_end + length).min(data.len())]).into_owned();
    let host = headers.get("host").cloned().unwrap_or_default();
    let (status, content_type, answer) = stand.answer(Seen { method, host, target, headers, body });
    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        if status < 400 { "OK" } else { "Error" },
        answer.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// One test at a time; the stand-in answers with `handler` and forgets earlier requests.
struct Run {
    _turn: MutexGuard<'static, ()>,
    core: Core,
    dir: std::path::PathBuf,
}

impl Drop for Run {
    fn drop(&mut self) {
        *stand().handler.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn run(handler: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Run {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let stand = stand();
    *stand.handler.lock().unwrap() = Some(Arc::new(handler));
    stand.seen.lock().unwrap().clear();
    // Under native/target, as every test's data.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-data/translation")
        .join(uuid::Uuid::new_v4().to_string());
    let core = Core::open(&dir).unwrap();
    // No engine keys from an earlier test.
    for provider in ["deepl", "microsoft", "custom_llm"] {
        crate::credentials::delete_translation_api_key(provider).unwrap();
    }
    Run { _turn: turn, core, dir }
}

fn seen() -> Vec<Seen> {
    stand().seen.lock().unwrap().clone()
}

fn json_answer(value: Value) -> Answer {
    (200, "application/json", value.to_string())
}

fn config(provider: &str) -> SaveTranslationConfigRequest {
    SaveTranslationConfigRequest {
        provider: provider.into(),
        target_language: String::new(),
        auto_translate: "manual".into(),
        deepl_endpoint: String::new(),
        microsoft_region: "global".into(),
        custom_base_url: String::new(),
        custom_model: String::new(),
        api_key: None,
    }
}

fn segments(message_id: &str, target: &str, texts: &[&str]) -> TranslateSegmentsRequest {
    TranslateSegmentsRequest {
        message_id: message_id.into(),
        target_lang: target.into(),
        segments: texts.iter().map(|s| s.to_string()).collect(),
        force_refresh: false,
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tauri::async_runtime::block_on(future)
}

const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[test]
fn google_sends_the_batch_as_form_fields_and_reads_each_translation() {
    let r = run(|_| json_answer(json!([["你好，<a i=\"0\">世界</a>", "en"], ["第二段", "en"]])));
    r.core.save_translation_config(config("google")).unwrap();
    let out = block_on(r.core.translate_segments(segments(
        "m1",
        "zh-CN",
        &["Hello, <a i=\"0\">world</a>", "Second paragraph & more"],
    )))
    .unwrap();
    assert_eq!(out.translations, vec![Some("你好，<a i=\"0\">世界</a>".into()), Some("第二段".into())]);
    assert_eq!(out.detected_language.as_deref(), Some("en"));
    assert_eq!((out.provider.as_str(), out.provider_label.as_str(), out.from_cache), ("google", "Google 翻译", false));

    let seen = seen();
    assert_eq!(seen.len(), 1);
    let request = &seen[0];
    assert_eq!((request.method.as_str(), request.host.as_str()), ("POST", "translate.googleapis.com"));
    assert_eq!(request.path(), "/translate_a/t");
    assert_eq!(
        request.query(),
        vec![("client".into(), "dict-chrome-ex".into()), ("sl".into(), "auto".into()), ("tl".into(), "zh-CN".into())]
    );
    assert_eq!(request.header("user-agent"), CHROME);
    assert_eq!(request.header("content-type"), "application/x-www-form-urlencoded");
    assert_eq!(
        request.form(),
        vec![("q".into(), "Hello, <a i=\"0\">world</a>".into()), ("q".into(), "Second paragraph & more".into())]
    );
}

#[test]
fn google_asks_segment_by_segment_when_the_batch_is_refused_and_names_the_settings_when_all_fail() {
    let r = run(|seen| match seen.path() {
        "/translate_a/t" => (503, "text/plain", "unavailable".into()),
        _ => {
            let q = seen.query().into_iter().find(|(k, _)| k == "q").map(|(_, v)| v).unwrap_or_default();
            if q == "fails" {
                (500, "text/plain", "no".into())
            } else {
                json_answer(json!([[[format!("译:{q}"), q, null, null]], null, "en"]))
            }
        }
    });
    r.core.save_translation_config(config("google")).unwrap();
    // zh-TW is sent as zh-TW; one segment that fails stays untranslated.
    let out = block_on(r.core.translate_segments(segments("m1", "zh-TW", &["One", "fails", "Three"]))).unwrap();
    assert_eq!(out.translations, vec![Some("译:One".into()), None, Some("译:Three".into())]);
    assert_eq!(out.detected_language.as_deref(), Some("en"));
    let seen = seen();
    assert_eq!(seen.len(), 4);
    for (request, q) in seen[1..].iter().zip(["One", "fails", "Three"]) {
        assert_eq!((request.method.as_str(), request.host.as_str(), request.path()), ("GET", "translate.googleapis.com", "/translate_a/single"));
        assert_eq!(
            request.query(),
            vec![
                ("client".into(), "gtx".into()),
                ("sl".into(), "auto".into()),
                ("tl".into(), "zh-TW".into()),
                ("dt".into(), "t".into()),
                ("q".into(), q.into()),
            ]
        );
        assert_eq!(request.header("user-agent"), CHROME);
    }

    // Nothing translated at all: the desktop's error, and nothing cached.
    *stand().handler.lock().unwrap() = Some(Arc::new(|_: &Seen| (500, "text/plain", "down".to_owned())));
    let error = block_on(r.core.translate_segments(segments("m2", "zh-CN", &["Anything"]))).unwrap_err();
    assert_eq!(error.message(), "无法连接 Google 翻译服务，请检查网络或在「设置 → 翻译」切换为 AI / DeepL 等引擎");
    assert_eq!(r.core.clear_translation_cache().unwrap(), 1, "only the first, partly translated batch was cached");
}

#[test]
fn deepl_picks_free_or_pro_from_the_key_and_sends_html_with_the_key() {
    let r = run(|_| {
        json_answer(json!({ "translations": [
            { "detected_source_language": "EN", "text": "你好 <b i=\"0\">世界</b>" },
            { "detected_source_language": "EN", "text": "再见" },
        ]}))
    });
    let mut req = config("deepl");
    req.api_key = Some(" free-key:fx ".into());
    let saved = r.core.save_translation_config(req).unwrap();
    assert!(saved.has_api_key);
    let out = block_on(r.core.translate_segments(segments("m1", "zh-CN", &["Hello <b i=\"0\">world</b>", "Bye"]))).unwrap();
    assert_eq!(out.translations, vec![Some("你好 <b i=\"0\">世界</b>".into()), Some("再见".into())]);
    assert_eq!(out.detected_language.as_deref(), Some("en"));
    assert_eq!(out.provider_label, "DeepL");

    let mut req = config("deepl");
    req.api_key = Some("pro-key".into());
    r.core.save_translation_config(req).unwrap();
    block_on(r.core.translate_segments(segments("m1", "en", &["你好"]))).unwrap();

    let seen = seen();
    assert_eq!(seen.len(), 2);
    let (free, pro) = (&seen[0], &seen[1]);
    assert_eq!((free.method.as_str(), free.host.as_str(), free.target.as_str()), ("POST", "api-free.deepl.com", "/v2/translate"));
    assert_eq!(free.header("authorization"), "DeepL-Auth-Key free-key:fx");
    assert_eq!(
        free.json(),
        json!({ "text": ["Hello <b i=\"0\">world</b>", "Bye"], "target_lang": "ZH-HANS", "tag_handling": "html" })
    );
    assert_eq!((pro.host.as_str(), pro.target.as_str()), ("api.deepl.com", "/v2/translate"));
    assert_eq!(pro.header("authorization"), "DeepL-Auth-Key pro-key");
    assert_eq!(pro.json()["target_lang"], "EN-US");
}

#[test]
fn deepl_uses_a_configured_address_and_reports_refusals() {
    let r = run(|_| (403, "application/json", r#"{"message":"Wrong key"}"#.into()));
    let mut req = config("deepl");
    req.deepl_endpoint = format!("{}/v2/translate", stand().plain);
    req.api_key = Some("bad-key".into());
    r.core.save_translation_config(req).unwrap();
    let error = block_on(r.core.translate_segments(segments("m1", "ja", &["Hello"]))).unwrap_err();
    assert_eq!(error.message(), r#"DeepL 接口返回错误 (403 Forbidden): {"message":"Wrong key"}"#);
    let seen = seen();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].host.as_str(), seen[0].target.as_str()), (stand().plain.trim_start_matches("http://"), "/v2/translate"));
    assert_eq!(seen[0].json()["target_lang"], "JA");

    // An address that isn't HTTPS (other than this computer's) is refused when saved.
    let mut req = config("deepl");
    req.deepl_endpoint = "http://deepl.example.test/v2/translate".into();
    assert_eq!(r.core.save_translation_config(req).unwrap_err().message(), "AI 服务需使用 HTTPS，本机服务可使用 HTTP");
}

#[test]
fn microsoft_sends_html_with_the_key_and_a_regional_resource_s_region() {
    let r = run(|_| {
        json_answer(json!([
            { "detectedLanguage": { "language": "en", "score": 1.0 }, "translations": [{ "text": "早上好", "to": "zh-Hans" }] },
            { "detectedLanguage": { "language": "en", "score": 1.0 }, "translations": [{ "text": "<a i=\"0\">链接</a>", "to": "zh-Hans" }] },
        ]))
    });
    let mut req = config("microsoft");
    req.api_key = Some("ms-key".into());
    req.microsoft_region = "eastasia".into();
    r.core.save_translation_config(req).unwrap();
    let out = block_on(r.core.translate_segments(segments("m1", "zh-CN", &["Good morning", "<a i=\"0\">Link</a>"]))).unwrap();
    assert_eq!(out.translations, vec![Some("早上好".into()), Some("<a i=\"0\">链接</a>".into())]);
    assert_eq!((out.detected_language.as_deref(), out.provider_label.as_str()), (Some("en"), "微软翻译"));

    // The global resource sends no region.
    let mut req = config("microsoft");
    req.microsoft_region = "".into();
    let saved = r.core.save_translation_config(req).unwrap();
    assert_eq!(saved.microsoft_region, "global");
    assert!(saved.has_api_key, "the key saved before is kept");
    block_on(r.core.translate_segments(segments("m1", "zh-TW", &["Good morning"]))).unwrap();

    let seen = seen();
    assert_eq!(seen.len(), 2);
    let request = &seen[0];
    assert_eq!((request.method.as_str(), request.host.as_str(), request.path()), ("POST", "api.cognitive.microsofttranslator.com", "/translate"));
    assert_eq!(
        request.query(),
        vec![("api-version".into(), "3.0".into()), ("to".into(), "zh-Hans".into()), ("textType".into(), "html".into())]
    );
    assert_eq!(request.header("ocp-apim-subscription-key"), "ms-key");
    assert_eq!(request.header("ocp-apim-subscription-region"), "eastasia");
    assert_eq!(request.json(), json!([{ "Text": "Good morning" }, { "Text": "<a i=\"0\">Link</a>" }]));
    assert_eq!(seen[1].query()[1], ("to".into(), "zh-Hant".into()));
    assert!(!seen[1].headers.contains_key("ocp-apim-subscription-region"));
}

/// An OpenAI-compatible answer whose content is `content`.
/// Microsoft's answer for each text: `texts` in the order asked.
fn edge_answer(texts: &[&str]) -> Answer {
    json_answer(Value::Array(
        texts
            .iter()
            .map(|t| json!({ "detectedLanguage": { "language": "en", "score": 1.0 }, "translations": [{ "text": t, "to": "zh-Hans" }] }))
            .collect(),
    ))
}

#[test]
fn microsoft_without_a_key_sends_text_with_marked_tags_and_puts_the_tags_back() {
    let r = run(|seen| {
        let asked: Vec<String> = serde_json::from_str(&seen.body).unwrap();
        if asked[0].starts_with("Good morning") {
            // The second comes back with a mark lost.
            edge_answer(&["早上好，<x0>世界</x0> & 你", "查看门户<x0/>团队", "5 < 6"])
        } else {
            edge_answer(&["查看", "门户", "团队"])
        }
    });
    r.core.save_translation_config(config("bing")).unwrap();
    let saved = r.core.translation_config().unwrap();
    assert!(saved.has_api_key, "the engine needs no key");
    let out = block_on(r.core.translate_segments(segments(
        "m1",
        "zh-CN",
        &["Good morning, <a i=\"0\">world</a> &amp; you", "See <b i=\"0\">the portal</b><br i=\"1\"> Team", "5 &lt; 6"],
    )))
    .unwrap();
    assert_eq!(
        out.translations,
        vec![
            Some("早上好，<a i=\"0\">世界</a> &amp; 你".into()),
            // Its texts one by one, each tag where it was.
            Some("查看 <b i=\"0\">门户</b><br i=\"1\"> 团队".into()),
            Some("5 &lt; 6".into()),
        ]
    );
    assert_eq!((out.detected_language.as_deref(), out.provider.as_str(), out.provider_label.as_str()), (Some("en"), "bing", "微软翻译"));

    let seen = seen();
    assert_eq!(seen.len(), 2);
    for request in &seen {
        assert_eq!((request.method.as_str(), request.host.as_str(), request.path()), ("POST", "edge.microsoft.com", "/translate/translatetext"));
        assert_eq!(
            request.query(),
            vec![("from".into(), "".into()), ("to".into(), "zh-Hans".into()), ("isEnterpriseClient".into(), "false".into())]
        );
        assert!(request.header("user-agent").contains("Edg/"));
        assert!(request.header("content-type").starts_with("application/json"));
        assert_eq!(request.header("ocp-apim-subscription-key"), "", "no key goes with it");
    }
    assert_eq!(seen[0].json(), json!(["Good morning, <x0>world</x0> & you", "See <x0>the portal</x0><x2/> Team", "5 < 6"]));
    assert_eq!(seen[1].json(), json!(["See", "the portal", "Team"]));
}

#[test]
fn microsoft_without_a_key_asks_in_batches_and_reports_a_refusal() {
    let r = run(|seen| {
        let asked: Vec<String> = serde_json::from_str(&seen.body).unwrap();
        let answers: Vec<String> = asked.iter().map(|t| format!("译{}", t.len())).collect();
        edge_answer(&answers.iter().map(String::as_str).collect::<Vec<_>>())
    });
    r.core.save_translation_config(config("bing")).unwrap();
    // 120 short texts go fifty at a time; a text over the size of a request goes alone.
    let long = "word ".repeat(1040);
    let mut texts: Vec<String> = (0..120).map(|i| format!("text {i}")).collect();
    texts.push(long.clone());
    texts.push("after".into());
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let out = block_on(r.core.translate_segments(segments("m2", "zh-TW", &refs))).unwrap();
    assert_eq!(out.translations.len(), 122);
    assert!(out.translations.iter().all(Option::is_some));
    assert_eq!(out.translations[120].as_deref(), Some(format!("译{}", long.len()).as_str()));
    let sizes: Vec<usize> = seen().iter().map(|s| s.json().as_array().map_or(0, Vec::len)).collect();
    assert_eq!(sizes, vec![50, 50, 20, 1, 1]);
    assert_eq!(seen()[0].query()[1], ("to".into(), "zh-Hant".into()));
    drop(r);

    let r = run(|_| (429, "application/json", "{\"error\":\"too many\"}".into()));
    r.core.save_translation_config(config("bing")).unwrap();
    let err = block_on(r.core.translate_segments(segments("m3", "zh-CN", &["Hello"]))).unwrap_err();
    assert!(err.message().starts_with("微软翻译接口返回错误 (429"), "{}", err.message());
}

fn chat_answer(content: Value) -> Answer {
    json_answer(json!({ "choices": [{ "message": { "role": "assistant", "content": content.to_string() } }] }))
}

#[test]
fn custom_and_assistant_models_get_the_desktop_prompt_and_must_answer_every_segment() {
    let r = run(|seen| {
        let user: Value = serde_json::from_str(seen.json()["messages"][1]["content"].as_str().unwrap_or("")).unwrap_or(Value::Null);
        let segments = user["segments"].as_array().cloned().unwrap_or_default();
        if segments.len() == 3 {
            // One short: the desktop refuses the batch.
            return chat_answer(json!({ "detectedLanguage": "en", "translations": ["一", "二"] }));
        }
        let out: Vec<String> = segments.iter().map(|s| format!("[{}]", s.as_str().unwrap_or(""))).collect();
        // Wrapped in a code fence, which the desktop strips.
        let content = format!("```json\n{}\n```", json!({ "detectedLanguage": "en", "translations": out }));
        json_answer(json!({ "choices": [{ "message": { "content": content } }] }))
    });
    let base = format!("{}/v1", stand().plain);

    let mut req = config("custom_llm");
    req.custom_base_url = base.clone();
    req.custom_model = "mail-model".into();
    req.api_key = Some("sk-custom".into());
    assert!(r.core.save_translation_config(req).unwrap().has_api_key);
    let out = block_on(r.core.translate_segments(segments("m1", "zh-CN", &["Hello <i i=\"0\">there</i>", "Bye"]))).unwrap();
    assert_eq!(out.translations, vec![Some("[Hello <i i=\"0\">there</i>]".into()), Some("[Bye]".into())]);
    assert_eq!((out.detected_language.as_deref(), out.provider_label.as_str()), (Some("en"), "自定义 AI 翻译"));
    let error = block_on(r.core.translate_segments(segments("m1", "zh-CN", &["a", "b", "c"]))).unwrap_err();
    assert_eq!(error.message(), "AI 翻译返回段数不匹配（期望 3，收到 2）");

    // The AI assistant's own settings and key.
    r.core
        .save_ai_config(SaveAiConfigRequest {
            enabled: true,
            provider_preset: "custom".into(),
            base_url: base.clone(),
            model: "assistant-model".into(),
            auto_analyze_phishing: false,
            api_key: Some("sk-assistant".into()),
            extra_body: Some(r#"{"enable_thinking":false}"#.into()),
            thinking_enabled: Some(true),
        })
        .unwrap();
    r.core.save_translation_config(config("ai")).unwrap();
    let out = block_on(r.core.translate_segments(segments("m1", "ja", &["Hello"]))).unwrap();
    assert_eq!((out.translations[0].as_deref(), out.provider.as_str(), out.provider_label.as_str()), (Some("[Hello]"), "ai", "AI 助手"));

    let seen = seen();
    assert_eq!(seen.len(), 3);
    let custom = &seen[0];
    assert_eq!((custom.method.as_str(), custom.path()), ("POST", "/v1/chat/completions"));
    assert_eq!(custom.header("authorization"), "Bearer sk-custom");
    let body = custom.json();
    assert_eq!(body["model"], "mail-model");
    assert_eq!(body["temperature"], 0.2);
    assert_eq!(body["response_format"], json!({ "type": "json_object" }));
    assert!(body.get("stream").is_none());
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("你是 Waft 的专业邮件翻译引擎。请将输入的 segments 数组逐项精准、地道地翻译为 简体中文 (Simplified Chinese)。"));
    assert_eq!(
        serde_json::from_str::<Value>(body["messages"][1]["content"].as_str().unwrap()).unwrap(),
        json!({ "targetLanguage": "zh-CN", "segments": ["Hello <i i=\"0\">there</i>", "Bye"] })
    );
    let assistant = &seen[2];
    assert_eq!(assistant.header("authorization"), "Bearer sk-assistant");
    assert_eq!(assistant.json()["model"], "assistant-model");
    assert_eq!(assistant.json()["enable_thinking"], true);
    assert!(custom.json().get("enable_thinking").is_none());
    assert!(assistant.json()["messages"][0]["content"].as_str().unwrap().contains("日本語 (Japanese)"));
}

#[test]
fn translations_are_cached_per_engine_model_target_and_text_until_cleared() {
    let r = run(|seen| {
        let n = seen.form().len();
        json_answer(Value::Array((0..n).map(|i| json!([format!("译{i}"), "en"])).collect()))
    });
    r.core.save_translation_config(config("google")).unwrap();
    let ask = |target: &str, texts: &[&str], force: bool| {
        let mut req = segments("m1", target, texts);
        req.force_refresh = force;
        block_on(r.core.translate_segments(req)).unwrap()
    };
    let first = ask("zh-CN", &["Hello", "World"], false);
    assert!(!first.from_cache);
    let again = ask("zh-CN", &["Hello", "World"], false);
    assert!(again.from_cache);
    assert_eq!(again.translations, first.translations);
    assert_eq!(again.detected_language.as_deref(), Some("en"));
    assert_eq!(seen().len(), 1, "the second batch came from the cache");

    // Another target, other text or a forced refresh asks the service again.
    assert!(!ask("ja", &["Hello", "World"], false).from_cache);
    assert!(!ask("zh-CN", &["Hello"], false).from_cache);
    assert!(!ask("zh-CN", &["Hello", "World"], true).from_cache);
    assert_eq!(seen().len(), 4);
    // So does another engine: the cache key names it.
    let mut req = config("microsoft");
    req.api_key = Some("ms-key".into());
    r.core.save_translation_config(req).unwrap();
    *stand().handler.lock().unwrap() =
        Some(Arc::new(|_: &Seen| json_answer(json!([{ "translations": [{ "text": "微软" }] }, { "translations": [{ "text": "译" }] }]))));
    assert!(!ask("zh-CN", &["Hello", "World"], false).from_cache);
    assert_eq!(seen().len(), 5);

    // Clearing removes every cached batch (zh-CN ×2 for Google — the forced one replaced
    // the first — ja, the single segment, and Microsoft's).
    assert_eq!(r.core.clear_translation_cache().unwrap(), 4);
    assert_eq!(r.core.clear_translation_cache().unwrap(), 0);
    assert!(!ask("zh-CN", &["Hello", "World"], false).from_cache);
    assert_eq!(seen().len(), 6);
    // An empty batch asks nothing.
    let empty = ask("zh-CN", &[], false);
    assert!(empty.translations.is_empty() && !empty.from_cache);
    assert_eq!(seen().len(), 6);
}

#[test]
fn the_engine_test_tries_a_typed_key_without_saving_it() {
    let r = run(|seen| match seen.header("authorization") {
        "DeepL-Auth-Key typed:fx" => json_answer(json!({ "translations": [{ "detected_source_language": "EN", "text": "您好，您的月度账单已可查看。" }] })),
        _ => (403, "text/plain", "Forbidden".into()),
    });
    let mut req = config("deepl");
    req.api_key = Some("typed:fx".into());
    let ok = block_on(r.core.test_translation_config(req.clone())).unwrap();
    assert!(ok.ok);
    assert_eq!(ok.message, "DeepL 连接成功");
    assert_eq!(ok.translated_sample, "您好，您的月度账单已可查看。");
    assert_eq!(ok.detected_language.as_deref(), Some("en"));
    let sample = seen();
    assert_eq!(sample[0].json()["text"], json!(["Hello, your monthly invoice is ready to review."]));
    // With no target chosen, the interface language's: a new database's settings name none,
    // which `effective_translation_target` reads as English.
    assert_eq!(r.core.settings().unwrap().language, "");
    assert_eq!(sample[0].json()["target_lang"], "EN-US");
    // Nothing was saved: the default engine, and no DeepL key.
    assert_eq!(r.core.translation_config().unwrap().provider, "google");
    assert!(crate::credentials::load_translation_api_key("deepl").is_none());

    req.api_key = Some("wrong:fx".into());
    let refused = block_on(r.core.test_translation_config(req)).unwrap();
    assert!(!refused.ok);
    assert_eq!(refused.message, "DeepL 接口返回错误 (403 Forbidden): Forbidden");
    assert!(refused.translated_sample.is_empty());
}

#[test]
fn keys_live_in_the_credential_store_and_missing_setup_is_reported_before_any_request() {
    let r = run(|_| json_answer(json!([])));
    let ask = |provider: &str| block_on(r.core.translate_segments(segments("m1", "zh-CN", &["Hello"]))).map_err(|e| (provider.to_owned(), e.message().to_owned()));

    r.core.save_translation_config(config("deepl")).unwrap();
    assert_eq!(ask("deepl").unwrap_err().1, "请先在「设置 → 翻译」中填写 DeepL API Key");
    r.core.save_translation_config(config("microsoft")).unwrap();
    assert_eq!(ask("microsoft").unwrap_err().1, "请先在「设置 → 翻译」中填写微软翻译 Subscription Key");
    r.core.save_translation_config(config("custom_llm")).unwrap();
    assert_eq!(ask("custom_llm").unwrap_err().1, "请先在「设置 → 翻译」中填写自定义 AI 翻译的 Base URL 与模型名称");
    let mut remote = config("custom_llm");
    remote.custom_base_url = "https://models.example.test/v1".into();
    remote.custom_model = "m".into();
    r.core.save_translation_config(remote).unwrap();
    assert_eq!(ask("custom_llm").unwrap_err().1, "请先在「设置 → 翻译」中填写自定义 AI 翻译的 API Key");
    r.core.save_translation_config(config("ai")).unwrap();
    assert_eq!(ask("ai").unwrap_err().1, "请先在「设置 → AI 与安全」中启用 AI 助手并配置 API Key");
    assert!(seen().is_empty(), "nothing was sent");

    // A key is kept in the process's credential store, not in the database, and an empty
    // key removes it.
    let mut req = config("microsoft");
    req.api_key = Some("  stored-key  ".into());
    assert!(r.core.save_translation_config(req).unwrap().has_api_key);
    assert_eq!(crate::credentials::load_translation_api_key("microsoft").as_deref(), Some("stored-key"));
    assert_eq!(::keyring::current(), ::keyring::CredentialStore::Memory);
    let stored = std::fs::read(r.core.database_path()).unwrap();
    assert!(!stored.windows(10).any(|w| w == b"stored-key"));
    let mut req = config("microsoft");
    req.api_key = Some(String::new());
    assert!(!r.core.save_translation_config(req).unwrap().has_api_key);
    assert!(crate::credentials::load_translation_api_key("microsoft").is_none());
    // A local model needs no key.
    let mut local = config("custom_llm");
    local.custom_base_url = format!("{}/v1", stand().plain);
    local.custom_model = "m".into();
    assert!(r.core.save_translation_config(local).unwrap().has_api_key);
}


#[test]
fn only_the_stand_in_answers_the_fixed_names_and_other_names_do_not_resolve() {
    let _r = run(|_| (200, "text/plain", "stand-in".into()));
    let client = crate::shim::http::test_routes::CLIENT.get().unwrap().clone();
    let (fixed, other) = block_on(async move {
        let fixed = client.get("https://api.deepl.com/v2/usage").send().await.unwrap().text().await.unwrap();
        let other = client.get("https://example.com/").send().await.map(|r| r.status());
        (fixed, other)
    });
    assert_eq!(fixed, "stand-in");
    assert!(other.is_err());
    assert_eq!(seen().len(), 1);
}
