use crate::models::{ProviderKind, SenderDomainAuth};
use crate::net_proxy::Via;
use base64::{
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use mail_auth::{
    common::crypto::Algorithm, AuthenticatedMessage, DkimResult, MessageAuthenticator,
};
use reqwest::{Client, Url};
use std::sync::OnceLock;
use std::time::Duration;

static AUTHENTICATOR: OnceLock<Result<MessageAuthenticator, String>> = OnceLock::new();

/// Fetch original bytes on explicit verification. Reconstructed EML and rendered HTML cannot verify a signature.
pub(crate) async fn fetch_original(
    client: &Client,
    base: &str,
    id: &str,
    token: &str,
    gmail: bool,
) -> Result<Vec<u8>, String> {
    const MAX_MIME: usize = 48 * 1024 * 1024;
    let mut url = Url::parse(base).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "邮箱地址无效")?
        .pop_if_empty()
        .push(id);
    if gmail {
        url.query_pairs_mut()
            .append_pair("format", "raw")
            .append_pair("fields", "raw");
    } else {
        url.path_segments_mut()
            .map_err(|_| "邮箱地址无效")?
            .push("$value");
    }
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(30))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "无法连接邮箱服务，请稍后再试".to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "邮箱未返回原始邮件（HTTP {}）",
            response.status().as_u16()
        ));
    }
    let limit = if gmail {
        MAX_MIME * 4 / 3 + 1024
    } else {
        MAX_MIME
    };
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "原始邮件下载中断")? {
        if bytes.len() + chunk.len() > limit {
            return Err("原始邮件太大，本次未核验".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if gmail {
        #[derive(serde::Deserialize)]
        struct Raw<'a> {
            raw: &'a str,
        }
        let raw: Raw = serde_json::from_slice(&bytes).map_err(|_| "Gmail 未返回原始邮件")?;
        let decoded = URL_SAFE_NO_PAD
            .decode(raw.raw)
            .or_else(|_| URL_SAFE.decode(raw.raw))
            .map_err(|_| "Gmail 原始邮件格式无效")?;
        if decoded.len() > MAX_MIME {
            return Err("原始邮件太大，本次未核验".into());
        }
        Ok(decoded)
    } else {
        Ok(bytes)
    }
}

// Only read DMARC from the cryptographically authenticated AAR for this provider and From.
// Skip comments (including nested/escaped text); unsupported or ambiguous syntax stays unknown.
fn sealed_dmarc(value: &[u8], service: &str, domain: &str) -> Option<bool> {
    let mut clean = String::new();
    let mut depth = 0usize;
    let mut escape = false;
    for ch in std::str::from_utf8(value).ok()?.chars() {
        if escape {
            escape = false;
            continue;
        }
        match ch {
            '\\' if depth > 0 => escape = true,
            '(' => {
                depth += 1;
                clean.push(' ');
            }
            ')' => {
                depth = depth.checked_sub(1)?;
            }
            _ if depth > 0 => {}
            // Quoted strings can contain delimiters. Decline to infer a result from them.
            '"' | '\\' => return None,
            _ => clean.push(ch.to_ascii_lowercase()),
        }
    }
    if depth != 0 {
        return None;
    }
    let mut clauses = clean.split(';');
    clauses
        .next()?
        .trim()
        .strip_prefix("i=")?
        .parse::<u32>()
        .ok()?;
    let mut authority = clauses.next()?.split_ascii_whitespace();
    if authority.next()? != service
        || !matches!(authority.next(), None | Some("1"))
        || authority.next().is_some()
    {
        return None;
    }
    let mut results = clauses.filter_map(|c| {
        let mut words = c.split_ascii_whitespace();
        Some((words.next()?.strip_prefix("dmarc=")?, words))
    });
    let (result, words) = results.next()?;
    if results.next().is_some() {
        return None;
    }
    let mut domains = words.filter_map(|v| v.strip_prefix("header.from="));
    if domains.next()? != domain || domains.next().is_some() {
        return None;
    }
    match result {
        "pass" => Some(true),
        "fail" => Some(false),
        _ => None,
    }
}

pub(crate) async fn verify_bytes(
    raw: &[u8],
    expected_from: &str,
    verifier: &MessageAuthenticator,
    sealer: &str,
    service: &str,
) -> SenderDomainAuth {
    use SenderDomainAuth::*;
    let Some(mut message) = AuthenticatedMessage::parse(raw) else {
        return Unknown;
    };
    if message.from.len() != 1
        || !message.from[0].eq_ignore_ascii_case(expected_from.trim())
        || message
            .headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(b"From"))
            .count()
            != 1
    {
        return Unknown;
    }
    let Some((_, domain)) = message.from[0].rsplit_once('@') else {
        return Unknown;
    };
    let domain = domain.to_ascii_lowercase();
    if let (Some(seal), Some(sig)) = (message.as_headers.last(), message.ams_headers.last()) {
        if seal.header.d.eq_ignore_ascii_case(sealer)
            && sig.header.d.eq_ignore_ascii_case(sealer)
            && seal.header.a != Algorithm::RsaSha1
            && sig.header.a != Algorithm::RsaSha1
            && sig.header.h.iter().any(|h| h.eq_ignore_ascii_case("from"))
        {
            let arc = verifier.verify_arc(&message).await;
            if arc.result() == &DkimResult::Pass {
                if let Some(pass) = arc
                    .sets()
                    .last()
                    .and_then(|s| sealed_dmarc(s.results.value, service, &domain))
                {
                    return if pass {
                        ProviderDmarcPass
                    } else {
                        ProviderDmarcFail
                    };
                }
            }
        }
    }
    // A valid exact-domain DKIM signature is independent evidence, even on forwards or when
    // the receiving service did not seal a DMARC result. Never infer a DMARC failure here.
    message.dkim_headers.retain(|s| {
        s.header.d.eq_ignore_ascii_case(&domain)
            && s.header.a != Algorithm::RsaSha1
            && s.header.h.iter().any(|h| h.eq_ignore_ascii_case("from"))
    });
    if !message.dkim_headers.is_empty()
        && verifier
            .verify_dkim(&message)
            .await
            .iter()
            .any(|s| s.result() == &DkimResult::Pass)
    {
        AlignedDkimPass
    } else {
        Unknown
    }
}

pub(crate) async fn verify_remote(
    via: Via,
    provider: &ProviderKind,
    id: &str,
    token: &str,
    from: &str,
) -> Result<SenderDomainAuth, String> {
    let (base, gmail, sealer, service) = match provider {
        ProviderKind::Gmail => (
            "https://gmail.googleapis.com/gmail/v1/users/me/messages/",
            true,
            "google.com",
            "mx.google.com",
        ),
        ProviderKind::Outlook => (
            "https://graph.microsoft.com/v1.0/me/messages/",
            false,
            "microsoft.com",
            "mx.microsoft.com",
        ),
        _ => return Ok(SenderDomainAuth::Unknown),
    };
    let client = crate::http::mail_original(via)?;
    let raw = fetch_original(client, base, id, token, gmail).await?;
    verify_with_public_keys(&raw, from, sealer, service).await
}

fn authenticator() -> Result<&'static MessageAuthenticator, String> {
    AUTHENTICATOR
        .get_or_init(|| {
            #[cfg(not(target_os = "android"))]
            let authenticator = MessageAuthenticator::new_cloudflare_tls().map_err(|_| ());
            #[cfg(target_os = "android")]
            let authenticator = cloudflare_on_android();
            authenticator.map_err(|()| "无法初始化签名公钥查询".to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// `new_cloudflare_tls`, with the certificate checked as those of the mail servers are: Android's
/// own check can only be asked from Java.
#[cfg(target_os = "android")]
fn cloudflare_on_android() -> Result<MessageAuthenticator, ()> {
    use mail_auth::hickory_resolver::config::{ResolverConfig, CLOUDFLARE};
    use mail_auth::hickory_resolver::{net::runtime::TokioRuntimeProvider, TokioResolver};
    let tls = super::tls::connector().map_err(|_| ())?;
    TokioResolver::builder_with_config(ResolverConfig::tls(&CLOUDFLARE), TokioRuntimeProvider::default())
        .with_tls_config(rustls::ClientConfig::clone(tls.config()))
        .build()
        .map(MessageAuthenticator)
        .map_err(|_| ())
}

async fn verify_with_public_keys(
    raw: &[u8],
    from: &str,
    sealer: &str,
    service: &str,
) -> Result<SenderDomainAuth, String> {
    tokio::time::timeout(
        Duration::from_secs(15),
        verify_bytes(raw, from, authenticator()?, sealer, service),
    )
    .await
    .map_err(|_| "签名公钥查询超时，请稍后再试".into())
}

/// Verify an original read over IMAP. Gmail and Outlook seal their DMARC result in ARC;
/// any other provider's letter can still carry the sender's own aligned DKIM signature.
pub(crate) async fn verify_original(
    provider: &ProviderKind,
    raw: &[u8],
    from: &str,
) -> Result<SenderDomainAuth, String> {
    let (sealer, service) = match provider {
        ProviderKind::Gmail => ("google.com", "mx.google.com"),
        ProviderKind::Outlook => ("microsoft.com", "mx.microsoft.com"),
        // No ARC sealer is trusted: only the sender's own signature can pass.
        _ => ("", ""),
    };
    verify_with_public_keys(raw, from, sealer, service).await
}

#[cfg(test)]
#[path = "authentication_tests.rs"]
mod tests;
