//! Works out the incoming and outgoing servers for a mail address.
//!
//! Evidence is ranked, strongest first:
//! 1. settings the domain publishes: its Autoconfig file, Thunderbird's ISP database and
//!    DNS SRV records;
//! 2. the hosted mail service its MX records point at;
//! 3. the domain's own mail host names;
//! 4. weaker hints, used when the MX host reveals nothing (a filtering gateway or an
//!    unknown host): where `autodiscover.` points, the SPF record, the MX provider's names.
//!
//! Every candidate is contacted. A server counts as verified once it greets as the
//! expected protocol over TLS with a certificate valid for its name, which a real
//! connection later requires. When a certificate is issued to other names (a domain's
//! `imap.` alias for a hosted service, say), those names are tried in its place.
//! Detection never logs in.

use crate::net_proxy::Via;
use crate::models::{AutoconfigResult, Pop3Security, ProviderKind};
use crate::providers::presets::{all_presets, match_known_domain};
use futures::future::join_all;
use futures::stream::{FuturesUnordered, StreamExt};
use mail_auth::hickory_resolver::proto::rr::{RData, RecordType};
use mail_auth::hickory_resolver::TokioResolver;
use regex::Regex;
use rustls::pki_types::ServerName;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

const HTTP_TIMEOUT: Duration = Duration::from_secs(4);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
const GREETING_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_CONFIG_BYTES: usize = 256 * 1024;
const MAX_REPLY_LINES: usize = 64;
const MAX_CHASED_NAMES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    Imap,
    Pop3,
    Smtp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Security {
    Tls,
    StartTls,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

impl Endpoint {
    fn new(host: impl Into<String>, port: u16, security: Security) -> Self {
        Self { host: host.into(), port, security }
    }
}

/// Servers a domain publishes for itself.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Published {
    pub imap: Vec<Endpoint>,
    pub pop3: Vec<Endpoint>,
    pub smtp: Vec<Endpoint>,
}

impl Published {
    fn is_empty(&self) -> bool {
        self.imap.is_empty() && self.pop3.is_empty() && self.smtp.is_empty()
    }
}

/// A hosted mail service and the servers its customers connect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Service {
    pub imap: Option<Endpoint>,
    pub smtp: Option<Endpoint>,
    /// Set for services that offer no IMAP access at all.
    pub unsupported: Option<&'static str>,
    /// The servers are a shared fallback, tried after the domain's own names.
    pub fallback: bool,
}

fn implicit_tls(imap: &str, smtp: &str) -> Service {
    Service {
        imap: Some(Endpoint::new(imap, 993, Security::Tls)),
        smtp: Some(Endpoint::new(smtp, 465, Security::Tls)),
        unsupported: None,
        fallback: false,
    }
}

fn submission(imap: &str, smtp: &str) -> Service {
    Service {
        imap: Some(Endpoint::new(imap, 993, Security::Tls)),
        smtp: Some(Endpoint::new(smtp, 587, Security::StartTls)),
        unsupported: None,
        fallback: false,
    }
}

fn without_imap(name: &'static str) -> Service {
    Service { imap: None, smtp: None, unsupported: Some(name), fallback: false }
}

/// Which piece of evidence named a candidate. The outgoing server is looked for in the
/// same evidence as the incoming one, so both come from one service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Autoconfig,
    Srv,
    Mx,
    Hint(usize),
    Own,
    Guess,
}

impl Origin {
    fn source(self) -> &'static str {
        match self {
            Origin::Autoconfig => "autoconfig",
            Origin::Srv => "dns",
            Origin::Mx => "mx",
            Origin::Hint(_) => "hint",
            Origin::Own => "probe",
            Origin::Guess => "mx-guess",
        }
    }
}

const TIER_PUBLISHED: u8 = 0;
const TIER_SRV: u8 = 1;
const TIER_MX: u8 = 2;
const TIER_OWN: u8 = 3;
const TIER_OWN_EXTRA: u8 = 4;
const TIER_HINT: u8 = 5;
const TIER_GUESS: u8 = 6;
/// Outgoing candidates rank the incoming server's own evidence (0) and its sibling
/// names (1) ahead of the shared tiers.
const SMTP_SHIFT: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    endpoint: Endpoint,
    origin: Origin,
    /// (tier, order within the list, position among names taken from a certificate)
    rank: (u8, u16, u8),
    chased: bool,
}

#[derive(Default)]
struct Candidates {
    list: Vec<Candidate>,
    order: u16,
}

impl Candidates {
    fn push(&mut self, tier: u8, origin: Origin, endpoint: Endpoint) {
        if !is_host_name(&endpoint.host) || self.list.iter().any(|c| c.endpoint == endpoint) {
            return;
        }
        self.order += 1;
        self.list.push(Candidate { endpoint, origin, rank: (tier, self.order, 0), chased: false });
    }

    fn push_host(&mut self, tier: u8, origin: Origin, host: &str, ports: &[(u16, Security)]) {
        for &(port, security) in ports {
            self.push(tier, origin, Endpoint::new(host, port, security));
        }
    }

    /// The candidates strongest first.
    fn ranked(mut self) -> Vec<Candidate> {
        self.list.sort_by_key(|c| c.rank);
        self.list
    }

    /// A domain's own host name, then the hosts its alias points at. Servers that close
    /// connections made under a name they do not know are reached through the target.
    /// A target named for another protocol (`pop.` when looking for IMAP) is preceded by
    /// the same service's name for this one.
    fn push_own(&mut self, tier: u8, host: &str, ports: &[(u16, Security)], evidence: &Evidence) {
        self.push_host(tier, Origin::Own, host, ports);
        let label = if ports == SMTP_PORTS.as_slice() {
            "smtp"
        } else if ports == POP3_PORTS.as_slice() {
            "pop3"
        } else {
            "imap"
        };
        for target in evidence.aliases_of(host) {
            if let Some((first, rest)) = target.split_once('.') {
                let foreign = ["imap", "pop", "smtp"].iter().any(|l| first.starts_with(l) && !first.starts_with(label));
                if foreign && rest.contains('.') {
                    self.push_host(tier, Origin::Own, &format!("{label}.{rest}"), ports);
                }
            }
            self.push_host(tier, Origin::Own, &target, ports);
        }
    }
}

const IMAP_PORTS: [(u16, Security); 2] = [(993, Security::Tls), (143, Security::StartTls)];
// Coremail installations (many Chinese universities and companies) send on 994.
const SMTP_PORTS: [(u16, Security); 3] = [(465, Security::Tls), (587, Security::StartTls), (994, Security::Tls)];
const POP3_PORTS: [(u16, Security); 2] = [(995, Security::Tls), (110, Security::StartTls)];

/// Everything learned about a domain before any server is contacted.
#[derive(Debug, Default, Clone)]
pub(crate) struct Evidence {
    pub domain: String,
    pub autoconfig: Published,
    pub srv: Published,
    pub mx: Vec<String>,
    pub mx_service: Option<Service>,
    /// Services suggested by Autodiscover and SPF, used when the MX host reveals nothing.
    pub hints: Vec<Service>,
    /// Thunderbird's settings for the MX provider's own domain.
    pub mx_guess: Published,
    /// Where the domain's own mail host names point (`imap.example.com` → a hosted server).
    pub aliases: Vec<(String, Vec<String>)>,
}

impl Evidence {
    /// The first hosts a name's DNS alias chain leads to.
    fn aliases_of(&self, host: &str) -> Vec<String> {
        self.aliases
            .iter()
            .find(|(name, _)| name == host)
            .map(|(_, chain)| chain.iter().take(2).cloned().collect())
            .unwrap_or_default()
    }

    fn smtp_for(&self, origin: Origin) -> Vec<Endpoint> {
        match origin {
            Origin::Autoconfig => self.autoconfig.smtp.clone(),
            Origin::Srv => self.srv.smtp.clone(),
            Origin::Mx => self.mx_service.iter().filter_map(|s| s.smtp.clone()).collect(),
            Origin::Hint(i) => self.hints.get(i).and_then(|s| s.smtp.clone()).into_iter().collect(),
            Origin::Guess => self.mx_guess.smtp.clone(),
            Origin::Own => Vec::new(),
        }
    }

    /// MX hosts run by someone else whose service is not recognised.
    fn unknown_third_party_mx(&self) -> Vec<&String> {
        if self.mx_service.is_some() {
            return Vec::new();
        }
        let own = registrable(&self.domain);
        self.mx
            .iter()
            .filter(|mx| registrable(mx) != own && !is_filtering_service(mx))
            .collect()
    }
}

/// `via`: how the mailbox will be reached, which is how its servers are tried.
pub(crate) async fn discover_autoconfig(via: Via, email: &str) -> AutoconfigResult {
    discover(via, email).await.0
}

pub(crate) async fn discover(via: Via, email: &str) -> (AutoconfigResult, Evidence) {
    let Some(domain) = mail_domain(email) else {
        return (unresolved(String::new(), String::new(), "invalid-domain"), Evidence::default());
    };
    if let Some(mut known) = match_known_domain(&domain) {
        annotate_provider(&mut known);
        return (known, Evidence { domain, ..Default::default() });
    }

    let net = Net::new(via);
    let evidence = gather_evidence(&net, &domain).await;

    if let Some(name) = evidence.mx_service.as_ref().and_then(|s| s.unsupported) {
        let mut result = unresolved(String::new(), String::new(), "mx");
        result.unsupported = Some(name.to_string());
        return (result, evidence);
    }

    let imap_list = imap_candidates(&evidence);
    let pop3_task = tokio::spawn(resolve(Protocol::Pop3, pop3_candidates(&evidence), net.clone()));
    // Look for the outgoing server alongside the incoming one, assuming the strongest
    // candidate wins; look again only when a different incoming server is chosen.
    let expected = imap_list.first().cloned();
    let early_list = smtp_candidates(&evidence, expected.as_ref());
    let (imap, early_smtp) = tokio::join!(
        resolve(Protocol::Imap, imap_list.clone(), net.clone()),
        resolve(Protocol::Smtp, early_list.clone(), net.clone()),
    );
    let as_expected = match &imap.best {
        Some(best) => expected.as_ref().is_some_and(|e| e.endpoint == best.endpoint),
        None => true,
    };
    let (smtp_list, smtp) = if as_expected {
        (early_list, early_smtp)
    } else {
        let list = smtp_candidates(&evidence, imap.best.as_ref());
        let smtp = resolve(Protocol::Smtp, list.clone(), net.clone()).await;
        (list, smtp)
    };
    let smtp_verified = smtp.best.is_some();
    // Unverified, the outgoing server is still taken from the evidence that named the
    // incoming one, or from what the domain publishes.
    let smtp_for = |imap: Option<&Candidate>| -> Option<Endpoint> {
        if let Some(best) = &smtp.best {
            return Some(best.endpoint.clone());
        }
        if let Some(first) = imap.and_then(|c| evidence.smtp_for(c.origin).into_iter().next()) {
            return Some(first);
        }
        smtp_list
            .iter()
            .find(|c| c.rank.0 < SMTP_SHIFT + TIER_OWN)
            .map(|c| c.endpoint.clone())
    };

    let tls_problem = imap
        .untrusted
        .as_ref()
        .map(|c| (c, "certificate"))
        .or_else(|| imap.outdated.as_ref().map(|c| (c, "outdated")));
    let from_hint = imap.best.as_ref().is_some_and(|best| matches!(best.origin, Origin::Hint(_)));
    let pop3 = if from_hint || (imap.best.is_none() && tls_problem.is_none()) {
        pop3_task.await.unwrap_or_default()
    } else {
        pop3_task.abort();
        Resolution::default()
    };
    // A hint (SPF, Autodiscover) is weaker than the domain's own servers: when one of
    // them offers POP3 under its own valid certificate, the mailbox lives there.
    let hint_overruled = from_hint && pop3.best.is_some();

    if let Some(imap_best) = imap.best.as_ref().filter(|_| !hint_overruled) {
        let smtp_choice = smtp_for(Some(imap_best));
        let mut result = resolved(&evidence.domain, imap_best, true, smtp_choice.as_ref(), smtp_verified);
        annotate_provider(&mut result);
        return (result, evidence);
    }

    if let Some((server, problem)) = tls_problem.filter(|_| imap.best.is_none()) {
        let smtp_choice = smtp_for(Some(server));
        let mut result = resolved(&evidence.domain, server, false, smtp_choice.as_ref(), smtp_verified);
        result.found = false;
        result.source = "tls-problem".into();
        result.tls_problem = Some(problem.into());
        return (result, evidence);
    }

    // Nothing answered as IMAP, not even with a mismatched certificate. Say so plainly
    // when the domain's servers offer POP3 instead.
    if imap.answered.is_none() || hint_overruled {
        if let Some(pop3_server) = pop3.best.or(pop3.answered) {
            let mut result = unresolved(String::new(), format!("smtp.{}", evidence.domain), "pop3");
            if let Some(smtp) = smtp_for(None) {
                apply_smtp(&mut result, &smtp);
            }
            result.smtp_verified = smtp_verified;
            result.pop3_only = true;
            result.pop3_security = Some(match pop3_server.endpoint.security {
                Security::Tls => Pop3Security::Tls,
                Security::StartTls => Pop3Security::StartTls,
            });
            result.pop3_host = Some(pop3_server.endpoint.host);
            result.pop3_port = Some(pop3_server.endpoint.port);
            return (result, evidence);
        }
    }

    // No server could be reached (often a network or proxy problem). Offer the settings
    // the evidence points at without claiming they work, otherwise the usual guess.
    if let Some(published) = imap_list.iter().find(|c| c.rank.0 < TIER_OWN || c.rank.0 == TIER_HINT) {
        let smtp_choice = smtp_for(Some(published));
        let mut result = resolved(&evidence.domain, published, false, smtp_choice.as_ref(), smtp_verified);
        annotate_provider(&mut result);
        return (result, evidence);
    }
    let domain = &evidence.domain;
    let result = unresolved(format!("imap.{domain}"), format!("smtp.{domain}"), "heuristic");
    (result, evidence)
}

async fn gather_evidence(net: &Net, domain: &str) -> Evidence {
    let autodiscover_name = format!("autodiscover.{domain}");
    let (autoconfig, srv, mx, spf, autodiscover, aliases) = tokio::join!(
        fetch_autoconfig(&net.http, domain),
        lookup_srv(net, domain),
        lookup_mx(net, domain),
        lookup_spf_includes(net, domain),
        dns_records(net, &autodiscover_name, ("CNAME", 5)),
        own_aliases(net, domain),
    );
    let mut evidence = Evidence {
        domain: domain.to_string(),
        autoconfig,
        srv,
        mx_service: service_for_mx(&mx),
        mx,
        aliases,
        ..Default::default()
    };

    if evidence.mx_service.is_none() {
        let hints = autodiscover
            .iter()
            .filter_map(|target| service_for_autodiscover(target))
            .chain(spf.iter().filter_map(|include| service_for_spf(include)));
        for hint in hints {
            if !evidence.hints.contains(&hint) {
                evidence.hints.push(hint);
            }
        }
        // Thunderbird also knows many providers by their own domain.
        let providers: Vec<String> = evidence.unknown_third_party_mx().iter().map(|mx| registrable(mx)).collect();
        if let Some(provider) = providers.first() {
            let url = format!("https://autoconfig.thunderbird.net/v1.1/{provider}");
            if let Some(xml) = fetch_text(&net.http, &url).await {
                evidence.mx_guess = parse_autoconfig_xml(&xml, domain);
            }
        }
    }
    evidence
}

/// The alias chains behind the domain's usual mail host names.
async fn own_aliases(net: &Net, domain: &str) -> Vec<(String, Vec<String>)> {
    let names: Vec<String> = ["imap", "mail", "pop3", "pop", "smtp"].iter().map(|p| format!("{p}.{domain}")).collect();
    join_all(names.into_iter().map(|name| async move {
        let chain = dns_records(net, &name, ("A", 5)).await;
        (name, chain)
    }))
    .await
    .into_iter()
    .filter(|(_, chain)| !chain.is_empty())
    .collect()
}

fn resolved(
    domain: &str,
    imap: &Candidate,
    imap_verified: bool,
    smtp: Option<&Endpoint>,
    smtp_verified: bool,
) -> AutoconfigResult {
    let mut result = unresolved(imap.endpoint.host.clone(), format!("smtp.{domain}"), imap.origin.source());
    result.found = true;
    result.imap_port = imap.endpoint.port;
    result.imap_tls = imap.endpoint.security == Security::Tls;
    result.imap_verified = imap_verified;
    if let Some(smtp) = smtp {
        apply_smtp(&mut result, smtp);
        result.smtp_verified = smtp_verified;
    }
    result
}

fn apply_smtp(result: &mut AutoconfigResult, smtp: &Endpoint) {
    result.smtp_host = smtp.host.clone();
    result.smtp_port = smtp.port;
    result.smtp_tls = match smtp.security {
        Security::Tls => "tls".into(),
        Security::StartTls => "starttls".into(),
    };
}

fn unresolved(imap_host: String, smtp_host: String, source: &str) -> AutoconfigResult {
    AutoconfigResult {
        imap_host,
        imap_port: 993,
        imap_tls: true,
        smtp_host,
        smtp_port: 465,
        smtp_tls: "tls".into(),
        source: source.into(),
        ..Default::default()
    }
}

/// Names the matching sign-in option and whether the server expects the IMAP ID command.
fn annotate_provider(result: &mut AutoconfigResult) {
    let host = result.imap_host.to_ascii_lowercase();
    if let Some(preset) = all_presets()
        .into_iter()
        .find(|p| p.id != ProviderKind::CustomImap && p.imap_host.eq_ignore_ascii_case(&host))
    {
        result.needs_imap_id = preset.needs_imap_id;
        result.provider = Some(preset.id);
        return;
    }
    // NetEase and Tencent block clients that do not identify themselves.
    let under = |suffix: &str| host == suffix || host.ends_with(&format!(".{suffix}"));
    result.needs_imap_id = ["163.com", "126.com", "188.com", "yeah.net", "netease.com", "qq.com"]
        .iter()
        .any(|suffix| under(suffix));
}

// ---------------------------------------------------------------------------
// Candidates
// ---------------------------------------------------------------------------

/// The domain the address's subdomain belongs to, for `user@mails.example.edu` say.
fn parent_domain(domain: &str) -> Option<String> {
    let parent = domain.split_once('.')?.1;
    (registrable(domain) != domain && parent.contains('.')).then(|| parent.to_string())
}

fn same_organisation_mx(evidence: &Evidence) -> Vec<&String> {
    let own = registrable(&evidence.domain);
    evidence.mx.iter().filter(|mx| registrable(mx) == own).collect()
}

fn imap_candidates(evidence: &Evidence) -> Vec<Candidate> {
    let domain = &evidence.domain;
    let mut c = Candidates::default();
    for endpoint in &evidence.autoconfig.imap {
        c.push(TIER_PUBLISHED, Origin::Autoconfig, endpoint.clone());
    }
    for endpoint in &evidence.srv.imap {
        c.push(TIER_SRV, Origin::Srv, endpoint.clone());
    }
    if let Some(service) = &evidence.mx_service {
        if let Some(imap) = service.imap.clone() {
            c.push(if service.fallback { TIER_GUESS } else { TIER_MX }, Origin::Mx, imap);
        }
    }

    c.push_own(TIER_OWN, &format!("imap.{domain}"), &IMAP_PORTS, evidence);
    c.push_own(TIER_OWN, &format!("mail.{domain}"), &IMAP_PORTS, evidence);
    // Many servers answer IMAP under the names given out for POP3, or under the domain
    // itself. The domain's own MX host comes last: it receives mail from other servers
    // and may later move behind a filtering service.
    for endpoint in evidence.autoconfig.pop3.iter().chain(&evidence.srv.pop3) {
        c.push_host(TIER_OWN_EXTRA, Origin::Own, &endpoint.host, &IMAP_PORTS);
    }
    for host in [format!("pop3.{domain}"), format!("pop.{domain}"), domain.clone()] {
        c.push_own(TIER_OWN_EXTRA, &host, &IMAP_PORTS, evidence);
    }
    if let Some(parent) = parent_domain(domain) {
        c.push_host(TIER_OWN_EXTRA, Origin::Own, &format!("imap.{parent}"), &IMAP_PORTS);
        c.push_host(TIER_OWN_EXTRA, Origin::Own, &format!("mail.{parent}"), &IMAP_PORTS);
    }
    for mx in same_organisation_mx(evidence) {
        c.push_host(TIER_OWN_EXTRA, Origin::Own, mx, &IMAP_PORTS);
    }

    for (index, hint) in evidence.hints.iter().enumerate() {
        if let Some(imap) = hint.imap.clone() {
            c.push(TIER_HINT, Origin::Hint(index), imap);
        }
    }
    for endpoint in &evidence.mx_guess.imap {
        c.push(TIER_GUESS, Origin::Guess, endpoint.clone());
    }
    for mx in evidence.unknown_third_party_mx() {
        let provider = registrable(mx);
        c.push_host(TIER_GUESS, Origin::Guess, &format!("imap.{provider}"), &IMAP_PORTS);
        c.push_host(TIER_GUESS, Origin::Guess, &format!("mail.{provider}"), &IMAP_PORTS);
        c.push_host(TIER_GUESS, Origin::Guess, mx, &IMAP_PORTS);
    }
    c.ranked()
}

/// The outgoing server is looked for first in the evidence that named the incoming
/// server, then under the incoming server's sibling names, then everywhere else.
fn smtp_candidates(evidence: &Evidence, imap: Option<&Candidate>) -> Vec<Candidate> {
    let domain = &evidence.domain;
    let mut c = Candidates::default();
    if let Some(imap) = imap {
        for endpoint in evidence.smtp_for(imap.origin) {
            c.push(0, imap.origin, endpoint);
        }
        for host in sibling_hosts(&imap.endpoint.host) {
            c.push_host(1, imap.origin, &host, &SMTP_PORTS);
        }
    }
    let shift = SMTP_SHIFT;
    for endpoint in &evidence.autoconfig.smtp {
        c.push(shift + TIER_PUBLISHED, Origin::Autoconfig, endpoint.clone());
    }
    for endpoint in &evidence.srv.smtp {
        c.push(shift + TIER_SRV, Origin::Srv, endpoint.clone());
    }
    if let Some(service) = &evidence.mx_service {
        if let Some(smtp) = service.smtp.clone() {
            c.push(shift + if service.fallback { TIER_GUESS } else { TIER_MX }, Origin::Mx, smtp);
        }
    }
    c.push_own(shift + TIER_OWN, &format!("smtp.{domain}"), &SMTP_PORTS, evidence);
    c.push_own(shift + TIER_OWN, &format!("mail.{domain}"), &SMTP_PORTS, evidence);
    c.push_host(shift + TIER_OWN_EXTRA, Origin::Own, domain, &SMTP_PORTS);
    if let Some(parent) = parent_domain(domain) {
        c.push_host(shift + TIER_OWN_EXTRA, Origin::Own, &format!("smtp.{parent}"), &SMTP_PORTS);
        c.push_host(shift + TIER_OWN_EXTRA, Origin::Own, &format!("mail.{parent}"), &SMTP_PORTS);
    }
    for mx in same_organisation_mx(evidence) {
        c.push_host(shift + TIER_OWN_EXTRA, Origin::Own, mx, &SMTP_PORTS);
    }
    for (index, hint) in evidence.hints.iter().enumerate() {
        if let Some(smtp) = hint.smtp.clone() {
            c.push(shift + TIER_HINT, Origin::Hint(index), smtp);
        }
    }
    for endpoint in &evidence.mx_guess.smtp {
        c.push(shift + TIER_GUESS, Origin::Guess, endpoint.clone());
    }
    // Once the incoming server is known, the outgoing one must belong to the same service
    // or to the mail domain itself, never to another service a weaker hint names.
    if let Some(imap) = imap {
        let service = registrable(&imap.endpoint.host);
        let own = registrable(domain);
        c.list.retain(|candidate| {
            let owner = registrable(&candidate.endpoint.host);
            candidate.origin == imap.origin || owner == service || owner == own
        });
    }
    c.ranked()
}

fn pop3_candidates(evidence: &Evidence) -> Vec<Candidate> {
    let domain = &evidence.domain;
    let mut c = Candidates::default();
    for endpoint in &evidence.autoconfig.pop3 {
        c.push(TIER_PUBLISHED, Origin::Autoconfig, endpoint.clone());
    }
    for endpoint in &evidence.srv.pop3 {
        c.push(TIER_SRV, Origin::Srv, endpoint.clone());
    }
    for host in [format!("pop3.{domain}"), format!("pop.{domain}"), format!("mail.{domain}"), domain.clone()] {
        c.push_own(TIER_OWN, &host, &POP3_PORTS, evidence);
    }
    c.ranked()
}

/// Names a service usually gives its outgoing server next to an incoming one.
pub(crate) fn sibling_hosts(imap_host: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    if let Some((first, rest)) = imap_host.split_once('.') {
        let tail = first
            .strip_prefix("imap")
            .or_else(|| first.strip_prefix("pop3"))
            .or_else(|| first.strip_prefix("pop"));
        if let Some(tail) = tail {
            hosts.push(format!("smtp{tail}.{rest}"));
            if !tail.is_empty() {
                hosts.push(format!("smtp.{rest}"));
            }
        }
    }
    hosts.push(imap_host.to_string());
    hosts
}

/// Recognises hosted mail services from the domain's MX hosts.
pub(crate) fn service_for_mx(mx_hosts: &[String]) -> Option<Service> {
    for mx in mx_hosts {
        let host = mx.trim_end_matches('.').to_ascii_lowercase();
        let under = |suffix: &str| host == suffix || host.ends_with(&format!(".{suffix}"));
        let first = host.split('.').next().unwrap_or_default();
        let found = if under("qq.com") {
            // Tencent Exmail receives on mxbiz*; the personal servers on mx1-3 and mxdomain.
            if first.starts_with("mxbiz") {
                implicit_tls("imap.exmail.qq.com", "smtp.exmail.qq.com")
            } else if matches!(first, "mx1" | "mx2" | "mx3" | "mxdomain") {
                implicit_tls("imap.qq.com", "smtp.qq.com")
            } else {
                continue;
            }
        } else if under("mxmail.netease.com") || under("ntesmail.com") {
            // NetEase names each mailbox family in the first label: vip163mx01, 188mx01...
            match first.trim_end_matches(|c: char| c.is_ascii_digit()) {
                "vip163mx" => implicit_tls("imap.vip.163.com", "smtp.vip.163.com"),
                "vip126mx" => implicit_tls("imap.vip.126.com", "smtp.vip.126.com"),
                "188mx" => implicit_tls("imap.188.com", "smtp.188.com"),
                "163mx" => implicit_tls("imap.163.com", "smtp.163.com"),
                "126mx" => implicit_tls("imap.126.com", "smtp.126.com"),
                "yeahmx" => implicit_tls("imap.yeah.net", "smtp.yeah.net"),
                _ => implicit_tls("imap.qiye.163.com", "smtp.qiye.163.com"),
            }
        } else if under("ym.163.com") {
            implicit_tls("imap.ym.163.com", "smtp.ym.163.com")
        } else if under("mxhichina.com") || under("qiye.aliyun.com") {
            implicit_tls("imap.qiye.aliyun.com", "smtp.qiye.aliyun.com")
        } else if under("feishu.cn") {
            implicit_tls("imap.feishu.cn", "smtp.feishu.cn")
        } else if under("larksuite.com") {
            implicit_tls("imap.larksuite.com", "smtp.larksuite.com")
        } else if under("263xmail.com") || under("263.net") {
            implicit_tls("imap.263.net", "smtp.263.net")
        } else if under("cstnet.cn") {
            implicit_tls("mail.cstnet.cn", "mail.cstnet.cn")
        } else if under("sina.net") {
            implicit_tls("imap.sina.net", "smtp.sina.net")
        } else if under("protection.partner.outlook.cn") {
            submission("partner.outlook.cn", "smtp.partner.outlook.cn")
        } else if under("protection.outlook.com") || under("mx.microsoft") {
            submission("outlook.office365.com", "smtp.office365.com")
        } else if under("google.com") || under("googlemail.com") {
            submission("imap.gmail.com", "smtp.gmail.com")
        } else if let Some(region) = zoho_region(&host) {
            implicit_tls(&format!("imappro.zoho.{region}"), &format!("smtppro.zoho.{region}"))
        } else if under("mail.icloud.com") {
            submission("imap.mail.me.com", "smtp.mail.me.com")
        } else if under("messagingengine.com") {
            implicit_tls("imap.fastmail.com", "smtp.fastmail.com")
        } else if under("yahoodns.net") {
            implicit_tls("imap.mail.yahoo.com", "smtp.mail.yahoo.com")
        } else if under("yandex.net") || under("yandex.ru") {
            implicit_tls("imap.yandex.com", "smtp.yandex.com")
        } else if under("mail.ru") {
            implicit_tls("imap.mail.ru", "smtp.mail.ru")
        } else if under("secureserver.net") {
            implicit_tls("imap.secureserver.net", "smtpout.secureserver.net")
        } else if under("privateemail.com") {
            implicit_tls("mail.privateemail.com", "mail.privateemail.com")
        } else if under("emailsrvr.com") {
            implicit_tls("secure.emailsrvr.com", "secure.emailsrvr.com")
        } else if under("mail.ovh.net") {
            implicit_tls("ssl0.ovh.net", "ssl0.ovh.net")
        } else if let Some(region) = ionos_region(&host) {
            implicit_tls(&format!("imap.ionos.{region}"), &format!("smtp.ionos.{region}"))
        } else if under("rzone.de") {
            implicit_tls("imap.strato.de", "smtp.strato.de")
        } else if under("mail.gandi.net") {
            implicit_tls("mail.gandi.net", "mail.gandi.net")
        } else if under("hostinger.com") {
            implicit_tls("imap.hostinger.com", "smtp.hostinger.com")
        } else if under("migadu.com") {
            implicit_tls("imap.migadu.com", "smtp.migadu.com")
        } else if under("purelymail.com") {
            implicit_tls("imap.purelymail.com", "smtp.purelymail.com")
        } else if under("mailbox.org") {
            implicit_tls("imap.mailbox.org", "smtp.mailbox.org")
        } else if under("infomaniak.ch") {
            implicit_tls("mail.infomaniak.com", "mail.infomaniak.com")
        } else if let Some(region) = workmail_region(&host) {
            implicit_tls(&format!("imap.mail.{region}.awsapps.com"), &format!("smtp.mail.{region}.awsapps.com"))
        } else if under("icoremail.net") {
            // Coremail's cloud receives the mail. Customers usually connect to their own
            // names; the shared servers are the fallback.
            Service { fallback: true, ..implicit_tls("imap.icoremail.net", "smtp.icoremail.net") }
        } else if under("protonmail.ch") || under("proton.me") {
            without_imap("proton")
        } else if under("tutanota.de") || under("tuta.com") || under("tutanota.com") {
            without_imap("tuta")
        } else {
            continue;
        };
        return Some(found);
    }
    None
}

fn zoho_region(host: &str) -> Option<&'static str> {
    const REGIONS: [&str; 8] = ["com", "eu", "com.cn", "in", "com.au", "jp", "sa", "uk"];
    REGIONS.into_iter().find(|region| host.ends_with(&format!(".zoho.{region}")))
}

fn ionos_region(host: &str) -> Option<&'static str> {
    let under = |suffix: &str| host.ends_with(&format!(".{suffix}"));
    if under("kundenserver.de") || under("ionos.de") {
        return Some("de");
    }
    ["co.uk", "fr", "es", "it", "com"]
        .into_iter()
        .find(|region| under(&format!("ionos.{region}")))
        .or_else(|| under("1and1.com").then_some("com"))
}

fn workmail_region(host: &str) -> Option<String> {
    let rest = host.strip_prefix("inbound-smtp.")?.strip_suffix(".amazonaws.com")?;
    (!rest.is_empty() && !rest.contains('.')).then(|| rest.to_string())
}

/// MX hosts of filtering services, which forward mail and say nothing about the mailbox.
fn is_filtering_service(host: &str) -> bool {
    const FILTERS: &[&str] = &[
        "pphosted.com", "ppe-hosted.com", "mimecast.com", "mimecast-offshore.com", "iphmx.com",
        "trendmicro.com", "trendmicro.eu", "messagelabs.com", "fortimailcloud.com",
        "cf-emailsecurity.net", "mailspamprotection.com", "barracudanetworks.com",
        "mailcontrol.com", "hornetsecurity.com", "antispamcloud.com", "spamexperts.com",
        "corpsmtp.net", "corpsmtp.cn", "corpemail.net", "corp-email.cn", "corp-email.com", "biz-email.net",
    ];
    let host = host.to_ascii_lowercase();
    FILTERS.iter().any(|f| host == *f || host.ends_with(&format!(".{f}")))
}

/// Services implied by an `autodiscover.` alias, which Outlook clients follow.
pub(crate) fn service_for_autodiscover(target: &str) -> Option<Service> {
    let target = target.trim_end_matches('.').to_ascii_lowercase();
    if target == "autodiscover.outlook.com" {
        return Some(submission("outlook.office365.com", "smtp.office365.com"));
    }
    if target == "autodiscover.partner.outlook.cn" {
        return Some(submission("partner.outlook.cn", "smtp.partner.outlook.cn"));
    }
    let region = target.strip_prefix("autodiscover.mail.")?.strip_suffix(".awsapps.com")?;
    (!region.contains('.')).then(|| {
        implicit_tls(&format!("imap.mail.{region}.awsapps.com"), &format!("smtp.mail.{region}.awsapps.com"))
    })
}

/// Mailbox services named by an SPF `include:`; sending-only services are ignored.
pub(crate) fn service_for_spf(include: &str) -> Option<Service> {
    Some(match include.trim_end_matches('.').to_ascii_lowercase().as_str() {
        "spf.protection.outlook.com" => submission("outlook.office365.com", "smtp.office365.com"),
        "spf.protection.partner.outlook.cn" => submission("partner.outlook.cn", "smtp.partner.outlook.cn"),
        "_spf.google.com" => submission("imap.gmail.com", "smtp.gmail.com"),
        "spf.mail.qq.com" => implicit_tls("imap.exmail.qq.com", "smtp.exmail.qq.com"),
        "spf.163.com" | "spf.qiye.163.com" | "spf.ntesmail.com" => {
            implicit_tls("imap.qiye.163.com", "smtp.qiye.163.com")
        }
        "spf.mxhichina.com" | "spf.qiye.aliyun.com" => implicit_tls("imap.qiye.aliyun.com", "smtp.qiye.aliyun.com"),
        "spf.feishu.cn" => implicit_tls("imap.feishu.cn", "smtp.feishu.cn"),
        "spf.263xmail.com" | "spf.263.net" => implicit_tls("imap.263.net", "smtp.263.net"),
        "spf.mail.cstnet.cn" => implicit_tls("mail.cstnet.cn", "mail.cstnet.cn"),
        "zoho.com" | "zohomail.com" => implicit_tls("imappro.zoho.com", "smtppro.zoho.com"),
        "zoho.eu" | "zohomail.eu" => implicit_tls("imappro.zoho.eu", "smtppro.zoho.eu"),
        "spf.messagingengine.com" => implicit_tls("imap.fastmail.com", "smtp.fastmail.com"),
        "icloud.com" => submission("imap.mail.me.com", "smtp.mail.me.com"),
        _ => return None,
    })
}

/// The organisation's domain for a host name, `example.co.uk` for `mx.mail.example.co.uk`.
fn registrable(host: &str) -> String {
    psl::domain_str(host).unwrap_or(host).to_string()
}

// ---------------------------------------------------------------------------
// Published settings: Autoconfig and DNS
// ---------------------------------------------------------------------------

async fn fetch_autoconfig(client: &reqwest::Client, domain: &str) -> Published {
    // The same order Thunderbird uses: the domain's own file first, then the shared ISP database.
    let urls = [
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml"),
        format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"),
        format!("https://autoconfig.thunderbird.net/v1.1/{domain}"),
    ];
    let documents = join_all(urls.iter().map(|url| fetch_text(client, url))).await;
    documents
        .into_iter()
        .flatten()
        .map(|xml| parse_autoconfig_xml(&xml, domain))
        .find(|published| !published.is_empty())
        .unwrap_or_default()
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Option<String> {
    let mut response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_CONFIG_BYTES {
            return None;
        }
    }
    String::from_utf8(body).ok()
}

pub(crate) fn parse_autoconfig_xml(xml: &str, domain: &str) -> Published {
    static BLOCK: once_cell::sync::Lazy<Regex> = once_cell::sync::Lazy::new(|| {
        Regex::new(r#"(?is)<(incomingServer|outgoingServer)\b([^>]*)>(.*?)</(?:incomingServer|outgoingServer)\s*>"#)
            .expect("valid server block pattern")
    });
    static KIND: once_cell::sync::Lazy<Regex> = once_cell::sync::Lazy::new(|| {
        Regex::new(r#"(?i)\btype\s*=\s*["']([a-z0-9]+)["']"#).expect("valid type pattern")
    });
    static FIELD: once_cell::sync::Lazy<Regex> = once_cell::sync::Lazy::new(|| {
        Regex::new(r#"(?is)<(hostname|port|socketType)>\s*([^<]*?)\s*</(?:hostname|port|socketType)>"#)
            .expect("valid field pattern")
    });

    let mut published = Published::default();
    for block in BLOCK.captures_iter(xml) {
        let Some(kind) = KIND.captures(&block[2]).map(|c| c[1].to_ascii_lowercase()) else {
            continue;
        };
        let (mut host, mut port, mut socket) = (None, None, None);
        for field in FIELD.captures_iter(&block[3]) {
            let value = field[2].to_string();
            match field[1].to_ascii_lowercase().as_str() {
                "hostname" if host.is_none() => host = Some(value),
                "port" if port.is_none() => port = value.parse::<u16>().ok(),
                "sockettype" if socket.is_none() => socket = Some(value.to_ascii_uppercase()),
                _ => {}
            }
        }
        let host = host
            .map(|h| replace_ignore_case(&h, "%EMAILDOMAIN%", domain).to_ascii_lowercase())
            .filter(|h| is_host_name(h));
        let security = match socket.as_deref() {
            Some("SSL") | Some("TLS") => Some(Security::Tls),
            Some("STARTTLS") => Some(Security::StartTls),
            _ => None, // Waft never sends a password over an unencrypted connection.
        };
        let (Some(host), Some(port), Some(security)) = (host, port, security) else {
            continue;
        };
        let endpoint = Endpoint::new(host, port, security);
        let list = match (&block[1].to_ascii_lowercase()[..], kind.as_str()) {
            ("incomingserver", "imap") => &mut published.imap,
            ("incomingserver", "pop3") => &mut published.pop3,
            ("outgoingserver", "smtp") => &mut published.smtp,
            _ => continue,
        };
        if !list.contains(&endpoint) {
            list.push(endpoint);
        }
    }
    published
}

fn replace_ignore_case(text: &str, needle: &str, replacement: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let needle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    while let Some(found) = lower[rest..].find(&needle) {
        out.push_str(&text[rest..rest + found]);
        out.push_str(replacement);
        rest += found + needle.len();
    }
    out.push_str(&text[rest..]);
    out
}

#[derive(serde::Deserialize)]
struct DohResponse {
    #[serde(rename = "Status")]
    status: Option<u32>,
    #[serde(rename = "Answer")]
    answer: Option<Vec<DohAnswer>>,
}

#[derive(serde::Deserialize)]
struct DohAnswer {
    #[serde(rename = "type")]
    record_type: Option<u16>,
    data: Option<String>,
}

/// What detection uses to reach the network: an HTTP client and the system's resolver.
#[derive(Clone)]
pub(crate) struct Net {
    http: reqwest::Client,
    dns: Option<Arc<TokioResolver>>,
    /// The way to the mail servers themselves.
    via: Via,
}

impl Net {
    pub(crate) fn new(via: Via) -> Self {
        Self {
            via,
            http: reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .proxy(crate::net_proxy::of_client(crate::net_proxy::Traffic::Web))
                .build()
                .unwrap_or_default(),
            dns: TokioResolver::builder_tokio().ok().and_then(|builder| builder.build().ok()).map(Arc::new),
        }
    }
}

const DOH_RESOLVERS: [&str; 2] = ["https://cloudflare-dns.com/dns-query", "https://dns.alidns.com/resolve"];

/// Looks records up through the system resolver, Cloudflare and AliDNS at once and uses
/// the first that returns any. One slow, blocked or rate-limited source does not hide a
/// record, and the system resolver keeps lookups local where it answers first.
/// `record_type` is the query type and the type of answers to keep, so ("A", 5) returns
/// the CNAME chain behind a name.
async fn dns_records(net: &Net, name: &str, record_type: (&str, u16)) -> Vec<String> {
    type Lookup<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Option<Vec<String>>> + Send + 'a>>;
    let mut lookups: FuturesUnordered<Lookup<'_>> = FuturesUnordered::new();
    if let Some(resolver) = &net.dns {
        lookups.push(Box::pin(system_records(resolver, name, record_type)));
    }
    for resolver in DOH_RESOLVERS {
        lookups.push(Box::pin(doh_records(&net.http, resolver, name, record_type)));
    }
    // Large TXT sets come back truncated from some resolvers, without the SPF record, so a
    // TXT answer only settles the lookup once it holds one. Otherwise all answers merge.
    let complete = |records: &[String]| match record_type.1 {
        16 => records.iter().any(|r| r.to_ascii_lowercase().contains("v=spf1")),
        _ => !records.is_empty(),
    };
    let mut merged: Vec<String> = Vec::new();
    while let Some(answer) = lookups.next().await {
        let Some(records) = answer else {
            continue;
        };
        let records: Vec<String> = records
            .into_iter()
            .map(|data| data.trim_end_matches('.').to_ascii_lowercase())
            .collect();
        if complete(&records) {
            return records;
        }
        for record in records {
            if !merged.contains(&record) {
                merged.push(record);
            }
        }
    }
    merged
}

async fn system_records(resolver: &TokioResolver, name: &str, record_type: (&str, u16)) -> Option<Vec<String>> {
    let query: RecordType = record_type.0.parse().ok()?;
    let wanted = RecordType::from(record_type.1);
    let lookup = tokio::time::timeout(HTTP_TIMEOUT, resolver.lookup(name, query)).await.ok()?.ok()?;
    Some(
        lookup
            .answers()
            .iter()
            .map(|record| &record.data)
            .filter(|data| data.record_type() == wanted)
            .filter_map(|data| {
                Some(match data {
                    RData::MX(mx) => format!("{} {}", mx.preference, mx.exchange),
                    RData::SRV(srv) => format!("{} {} {} {}", srv.priority, srv.weight, srv.port, srv.target),
                    // One record's strings are parts of a single value.
                    RData::TXT(txt) => txt.txt_data.iter().map(|part| String::from_utf8_lossy(part)).collect(),
                    RData::CNAME(_) => data.to_string(),
                    _ => return None,
                })
            })
            .collect(),
    )
}

async fn doh_records(client: &reqwest::Client, resolver: &str, name: &str, record_type: (&str, u16)) -> Option<Vec<String>> {
    let response = client
        .get(resolver)
        .query(&[("name", name), ("type", record_type.0)])
        .header("Accept", "application/dns-json")
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body: DohResponse = response.json().await.ok()?;
    // 0 is an answer, 3 means the name does not exist; both are final.
    if !matches!(body.status, Some(0) | Some(3)) {
        return None;
    }
    Some(
        body.answer
            .unwrap_or_default()
            .into_iter()
            .filter(|a| a.record_type == Some(record_type.1))
            .filter_map(|a| a.data)
            .collect(),
    )
}

async fn lookup_mx(net: &Net, domain: &str) -> Vec<String> {
    let mut records: Vec<(u16, String)> = dns_records(net, domain, ("MX", 15))
        .await
        .iter()
        .filter_map(|data| {
            let mut parts = data.split_whitespace();
            let preference = parts.next()?.parse().ok()?;
            let host = parts.next()?.trim_end_matches('.').to_string();
            is_host_name(&host).then_some((preference, host))
        })
        .collect();
    records.sort();
    records.into_iter().map(|(_, host)| host).collect()
}

async fn lookup_spf_includes(net: &Net, domain: &str) -> Vec<String> {
    let records = dns_records(net, domain, ("TXT", 16)).await;
    spf_includes(&records)
}

/// The `include:` and `redirect=` targets of a domain's SPF record.
pub(crate) fn spf_includes(txt_records: &[String]) -> Vec<String> {
    txt_records
        .iter()
        // Long TXT values arrive as several quoted strings.
        .map(|record| record.replace("\" \"", "").replace('"', ""))
        .filter(|record| record.trim_start().starts_with("v=spf1"))
        .flat_map(|record| {
            record
                .split_whitespace()
                .filter_map(|term| {
                    let term = term.trim_start_matches(['+', '~', '?']);
                    term.strip_prefix("include:").or_else(|| term.strip_prefix("redirect="))
                })
                .map(|target| target.trim_end_matches('.').to_ascii_lowercase())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// RFC 6186 service records, which say directly whether a domain offers IMAP or POP3.
async fn lookup_srv(net: &Net, domain: &str) -> Published {
    let services: [(&str, Protocol, Security); 6] = [
        ("_imaps._tcp", Protocol::Imap, Security::Tls),
        ("_imap._tcp", Protocol::Imap, Security::StartTls),
        ("_submissions._tcp", Protocol::Smtp, Security::Tls),
        ("_submission._tcp", Protocol::Smtp, Security::StartTls),
        ("_pop3s._tcp", Protocol::Pop3, Security::Tls),
        ("_pop3._tcp", Protocol::Pop3, Security::StartTls),
    ];
    let answers = join_all(services.iter().map(|(service, _, _)| {
        let name = format!("{service}.{domain}");
        async move { dns_records(net, &name, ("SRV", 33)).await }
    }))
    .await;

    let mut published = Published::default();
    for ((_, protocol, security), records) in services.iter().zip(answers) {
        let mut targets: Vec<(u16, Endpoint)> = records
            .iter()
            .filter_map(|data| parse_srv(data, *security))
            .collect();
        targets.sort_by_key(|(priority, _)| *priority);
        let list = match protocol {
            Protocol::Imap => &mut published.imap,
            Protocol::Pop3 => &mut published.pop3,
            Protocol::Smtp => &mut published.smtp,
        };
        for (_, endpoint) in targets {
            if !list.contains(&endpoint) {
                list.push(endpoint);
            }
        }
    }
    published
}

/// Parses "priority weight port target". A target of "." means the service is not offered.
pub(crate) fn parse_srv(data: &str, security: Security) -> Option<(u16, Endpoint)> {
    let mut parts = data.split_whitespace();
    let priority = parts.next()?.parse().ok()?;
    let _weight: u16 = parts.next()?.parse().ok()?;
    let port: u16 = parts.next()?.parse().ok()?;
    let target = parts.next()?.trim_end_matches('.').to_ascii_lowercase();
    (port != 0 && is_host_name(&target)).then(|| (priority, Endpoint::new(target, port, security)))
}

// ---------------------------------------------------------------------------
// Live probes
// ---------------------------------------------------------------------------

/// What a server said when contacted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Greeted as the protocol over TLS with a certificate valid for the name used.
    Usable,
    /// Speaks TLS, but its certificate is issued to these other names.
    WrongName(Vec<String>),
    /// Speaks TLS with a certificate that cannot be trusted (self-signed, expired...).
    Untrusted,
    /// Speaks TLS, but only versions or ciphers too old to use safely.
    Outdated,
    /// Greeted as the protocol but offered no usable encryption.
    Greets,
    Silent,
}

impl Outcome {
    fn answered(&self) -> bool {
        !matches!(self, Outcome::Silent)
    }
}

#[derive(Debug, Default, Clone)]
struct Resolution {
    /// The highest-ranked usable server.
    best: Option<Candidate>,
    /// The highest-ranked server that answered at all.
    answered: Option<Candidate>,
    /// The highest-ranked server whose certificate cannot be trusted.
    untrusted: Option<Candidate>,
    /// The highest-ranked server that only offers obsolete encryption.
    outdated: Option<Candidate>,
}

/// Probes every candidate at once and settles on the highest-ranked usable one, without
/// waiting for lower-ranked probes once the answer is certain. A certificate issued to
/// other names adds those names as candidates just after the one that presented it.
async fn resolve(protocol: Protocol, candidates: Vec<Candidate>, net: Net) -> Resolution {
    let mut slots: Vec<(Candidate, Option<Outcome>)> = candidates.into_iter().map(|c| (c, None)).collect();
    let mut pending: FuturesUnordered<_> = slots
        .iter()
        .enumerate()
        .map(|(index, (candidate, _))| probe_slot(net.via, protocol, index, candidate.endpoint.clone(), Some(net.clone())))
        .collect();

    while let Some((index, outcome, aliases)) = pending.next().await {
        if let Outcome::WrongName(names) = &outcome {
            let parent = slots[index].0.clone();
            if !parent.chased {
                let chased = chase(protocol, &parent.endpoint, names, &aliases);
                for (position, endpoint) in chased.into_iter().enumerate() {
                    if slots.iter().any(|(c, _)| c.endpoint == endpoint) {
                        continue;
                    }
                    let child = Candidate {
                        endpoint: endpoint.clone(),
                        origin: parent.origin,
                        rank: (parent.rank.0, parent.rank.1, position as u8 + 1),
                        chased: true,
                    };
                    slots.push((child, None));
                    pending.push(probe_slot(net.via, protocol, slots.len() - 1, endpoint, None));
                }
            }
        }
        slots[index].1 = Some(outcome);
        if let Some(winner) = settled(&slots) {
            return Resolution { best: Some(winner), ..summarise(&slots) };
        }
    }
    summarise(&slots)
}

/// Probes one candidate. When its certificate names other hosts and `net` is given,
/// also returns the names its DNS alias chain leads to.
fn probe_slot(
    via: Via,
    protocol: Protocol,
    index: usize,
    endpoint: Endpoint,
    net: Option<Net>,
) -> impl std::future::Future<Output = (usize, Outcome, Vec<String>)> {
    async move {
        let outcome = probe(via, protocol, &endpoint).await;
        let aliases = match (&outcome, net) {
            (Outcome::WrongName(_), Some(net)) => dns_records(&net, &endpoint.host, ("A", 5)).await,
            _ => Vec::new(),
        };
        (index, outcome, aliases)
    }
}

fn by_rank(slots: &[(Candidate, Option<Outcome>)]) -> Vec<&(Candidate, Option<Outcome>)> {
    let mut ordered: Vec<_> = slots.iter().collect();
    ordered.sort_by_key(|(candidate, _)| candidate.rank);
    ordered
}

/// The winning candidate once every higher-ranked probe has finished without success.
fn settled(slots: &[(Candidate, Option<Outcome>)]) -> Option<Candidate> {
    for (candidate, outcome) in by_rank(slots) {
        match outcome {
            None => return None,
            Some(Outcome::Usable) => return Some(candidate.clone()),
            Some(_) => continue,
        }
    }
    None
}

fn summarise(slots: &[(Candidate, Option<Outcome>)]) -> Resolution {
    let ordered = by_rank(slots);
    let first = |accept: &dyn Fn(&Outcome) -> bool| {
        ordered
            .iter()
            .find(|(_, outcome)| outcome.as_ref().is_some_and(accept))
            .map(|(candidate, _)| candidate.clone())
    };
    Resolution {
        best: first(&|o| *o == Outcome::Usable),
        answered: first(&Outcome::answered),
        untrusted: first(&|o| *o == Outcome::Untrusted),
        outdated: first(&|o| *o == Outcome::Outdated),
    }
}

/// Host names to try in place of one whose certificate names other hosts. The hosts
/// its DNS alias leads to come first when the certificate covers them, then names built
/// from the certificate's wildcards, then the certificate's exact names.
pub(crate) fn chase(protocol: Protocol, probed: &Endpoint, presented: &[String], aliases: &[String]) -> Vec<Endpoint> {
    let probed_label = probed.host.split('.').next().unwrap_or_default();
    let labels: &[&str] = match protocol {
        Protocol::Imap => &["imap", "mail"],
        Protocol::Smtp => &["smtp", "mail"],
        Protocol::Pop3 => &["pop3", "pop", "mail"],
    };
    let mut prefixes: Vec<&str> = labels.to_vec();
    if !prefixes.contains(&probed_label) {
        prefixes.push(probed_label);
    }
    let presented: Vec<String> = presented
        .iter()
        .take(40)
        .map(|name| name.trim_end_matches('.').to_ascii_lowercase())
        .collect();

    // An alias named for another protocol (pop.* when looking for IMAP) still works on
    // many services, but goes after the names built for this protocol.
    let foreign: &[&str] = match protocol {
        Protocol::Imap => &["pop", "smtp"],
        Protocol::Smtp => &["imap", "pop"],
        Protocol::Pop3 => &["imap", "smtp"],
    };
    let (covered, covered_foreign): (Vec<String>, Vec<String>) = aliases
        .iter()
        .map(|alias| alias.trim_end_matches('.').to_ascii_lowercase())
        .filter(|alias| presented.is_empty() || presented.iter().any(|name| certificate_covers(name, alias)))
        .partition(|alias| !foreign.iter().any(|label| alias.starts_with(label)));
    let mut expanded = Vec::new();
    let mut exact = Vec::new();
    for name in &presented {
        if let Some(base) = name.strip_prefix("*.") {
            if base.contains('.') {
                expanded.extend(prefixes.iter().map(|prefix| format!("{prefix}.{base}")));
            }
        } else {
            exact.push(name.clone());
        }
    }
    // Names that look like a mail host for this protocol go first.
    exact.sort_by_key(|name| !labels.iter().any(|l| name.starts_with(l)));

    let mut hosts: Vec<String> = Vec::new();
    for host in covered.into_iter().chain(expanded).chain(covered_foreign).chain(exact) {
        if host != probed.host && is_host_name(&host) && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
        .into_iter()
        .take(MAX_CHASED_NAMES)
        .map(|host| Endpoint::new(host, probed.port, probed.security))
        .collect()
}

/// Whether a certificate name (possibly a one-label wildcard) covers a host name.
fn certificate_covers(name: &str, host: &str) -> bool {
    match name.strip_prefix("*.") {
        Some(base) => host.split_once('.').is_some_and(|(_, rest)| rest == base),
        None => name == host,
    }
}

async fn probe(via: Via, protocol: Protocol, endpoint: &Endpoint) -> Outcome {
    tokio::time::timeout(PROBE_TIMEOUT, probe_endpoint(via, protocol, endpoint))
        .await
        .unwrap_or(Outcome::Silent)
}

async fn probe_endpoint(via: Via, protocol: Protocol, endpoint: &Endpoint) -> Outcome {
    let connect = crate::net_proxy::connect(via, &endpoint.host, endpoint.port);
    let Ok(Ok(tcp)) = tokio::time::timeout(CONNECT_TIMEOUT, connect).await else {
        return Outcome::Silent;
    };
    match endpoint.security {
        Security::Tls => match tls_handshake(&endpoint.host, tcp).await {
            Ok(tls) => {
                let mut stream = BufReader::new(tls);
                let greeted = timed(read_greeting(protocol, &mut stream)).await;
                if greeted {
                    let _ = goodbye(protocol, &mut stream).await;
                    Outcome::Usable
                } else {
                    Outcome::Silent
                }
            }
            Err(error) => certificate_outcome(&error).unwrap_or(Outcome::Silent),
        },
        Security::StartTls => {
            let mut stream = BufReader::new(tcp);
            if !timed(read_greeting(protocol, &mut stream)).await {
                return Outcome::Silent;
            }
            if protocol == Protocol::Pop3 {
                // Only used to explain that POP3 is offered, so the greeting is enough.
                let _ = goodbye(protocol, &mut stream).await;
                return Outcome::Greets;
            }
            if !timed(request_starttls(protocol, &mut stream)).await {
                return Outcome::Greets;
            }
            match tls_handshake(&endpoint.host, stream.into_inner()).await {
                Ok(_) => Outcome::Usable,
                Err(error) => certificate_outcome(&error).unwrap_or(Outcome::Greets),
            }
        }
    }
}

async fn timed(step: impl std::future::Future<Output = std::io::Result<bool>>) -> bool {
    matches!(tokio::time::timeout(GREETING_TIMEOUT, step).await, Ok(Ok(true)))
}

/// Classifies a failed TLS handshake: a certificate for other names, a certificate that
/// cannot be trusted, or a server that only offers obsolete versions or ciphers.
fn certificate_outcome(error: &std::io::Error) -> Option<Outcome> {
    use rustls::{AlertDescription, CertificateError};
    let tls_error = error.get_ref()?.downcast_ref::<rustls::Error>()?;
    match tls_error {
        rustls::Error::PeerIncompatible(_)
        | rustls::Error::AlertReceived(
            AlertDescription::HandshakeFailure | AlertDescription::ProtocolVersion | AlertDescription::InsufficientSecurity,
        ) => Some(Outcome::Outdated),
        rustls::Error::InvalidCertificate(CertificateError::NotValidForNameContext { presented, .. }) => {
            Some(Outcome::WrongName(presented.iter().filter_map(|name| presented_dns_name(name)).collect()))
        }
        rustls::Error::InvalidCertificate(CertificateError::NotValidForName) => Some(Outcome::WrongName(Vec::new())),
        rustls::Error::InvalidCertificate(_) => Some(Outcome::Untrusted),
        _ => None,
    }
}

/// rustls lists a certificate's names in their debug form, `DnsName("*.example.com")`.
pub(crate) fn presented_dns_name(name: &str) -> Option<String> {
    let name = name.trim();
    let inner = match name.strip_prefix("DnsName(") {
        Some(rest) => rest.strip_suffix(')')?.trim_matches('"'),
        None if name.contains('(') => return None, // IP addresses and other kinds
        None => name,
    };
    Some(inner.to_ascii_lowercase())
}

async fn tls_handshake(
    host: &str,
    tcp: TcpStream,
) -> std::io::Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let connector = crate::mail::tls::connector().map_err(std::io::Error::other)?;
    let name = ServerName::try_from(host.to_string())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    tokio::time::timeout(HANDSHAKE_TIMEOUT, connector.connect(name, tcp))
        .await
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))?
}

async fn read_line<R: AsyncBufRead + Unpin>(stream: &mut R) -> std::io::Result<String> {
    let mut line = String::new();
    let read = (&mut *stream).take(4096).read_line(&mut line).await?;
    if read == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(line)
}

/// Reads an SMTP reply, which may span several "250-" lines, and returns its code.
async fn read_smtp_reply<R: AsyncBufRead + Unpin>(stream: &mut R) -> std::io::Result<(u16, String)> {
    let mut text = String::new();
    for _ in 0..MAX_REPLY_LINES {
        let line = read_line(stream).await?;
        text.push_str(&line);
        let code = line.get(..3).and_then(|c| c.parse::<u16>().ok());
        let Some(code) = code else {
            return Ok((0, text));
        };
        if line.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, text));
        }
    }
    Ok((0, text))
}

pub(crate) fn greets_as(protocol: Protocol, line: &str) -> bool {
    let line = line.trim_start().to_ascii_uppercase();
    match protocol {
        Protocol::Imap => line.starts_with("* OK") || line.starts_with("* PREAUTH"),
        Protocol::Pop3 => line.split_ascii_whitespace().next() == Some("+OK"),
        Protocol::Smtp => line.starts_with("220"),
    }
}

async fn read_greeting<R: AsyncBufRead + Unpin>(protocol: Protocol, stream: &mut R) -> std::io::Result<bool> {
    if protocol == Protocol::Smtp {
        let (code, _) = read_smtp_reply(stream).await?;
        return Ok(code == 220);
    }
    Ok(greets_as(protocol, &read_line(stream).await?))
}

async fn request_starttls<S>(protocol: Protocol, stream: &mut BufReader<S>) -> std::io::Result<bool>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    match protocol {
        Protocol::Imap => {
            stream.get_mut().write_all(b"w1 STARTTLS\r\n").await?;
            for _ in 0..MAX_REPLY_LINES {
                let line = read_line(stream).await?.to_ascii_uppercase();
                if line.starts_with("W1 ") {
                    return Ok(line.starts_with("W1 OK"));
                }
            }
            Ok(false)
        }
        Protocol::Smtp => {
            stream.get_mut().write_all(b"EHLO [127.0.0.1]\r\n").await?;
            let (code, capabilities) = read_smtp_reply(stream).await?;
            if code != 250 || !capabilities.to_ascii_uppercase().contains("STARTTLS") {
                return Ok(false);
            }
            stream.get_mut().write_all(b"STARTTLS\r\n").await?;
            Ok(read_smtp_reply(stream).await?.0 == 220)
        }
        Protocol::Pop3 => Ok(false),
    }
}

async fn goodbye<S>(protocol: Protocol, stream: &mut BufReader<S>) -> std::io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let command: &[u8] = match protocol {
        Protocol::Imap => b"w9 LOGOUT\r\n",
        Protocol::Pop3 | Protocol::Smtp => b"QUIT\r\n",
    };
    stream.get_mut().write_all(command).await?;
    stream.get_mut().flush().await
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// The ASCII domain of a mail address, or `None` when it is not a usable host name.
pub(crate) fn mail_domain(email: &str) -> Option<String> {
    let (_, domain) = email.trim().rsplit_once('@')?;
    let domain = idna::domain_to_ascii(domain.trim().trim_end_matches('.')).ok()?;
    (is_host_name(&domain) && domain.contains('.')).then_some(domain)
}

pub(crate) fn is_host_name(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.parse::<std::net::IpAddr>().is_err()
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    fn hosts(candidates: &[Candidate]) -> Vec<(&str, u16)> {
        candidates.iter().map(|c| (c.endpoint.host.as_str(), c.endpoint.port)).collect()
    }

    fn evidence(domain: &str) -> Evidence {
        Evidence { domain: domain.into(), ..Default::default() }
    }

    #[test]
    fn reads_imap_pop3_and_smtp_servers_from_autoconfig() {
        let xml = r#"<?xml version="1.0"?>
            <clientConfig version="1.1"><emailProvider id="example.org">
              <incomingServer type="pop3">
                <hostname>pop3.%EMAILDOMAIN%</hostname><port>995</port><socketType>SSL</socketType>
              </incomingServer>
              <incomingServer type="imap">
                <socketType>STARTTLS</socketType><port>143</port><hostname>Mail.Example.org</hostname>
              </incomingServer>
              <incomingServer type="imap">
                <hostname>legacy.example.org</hostname><port>143</port><socketType>plain</socketType>
              </incomingServer>
              <outgoingServer type="smtp">
                <hostname>smtp.%EmailDomain%</hostname><port>587</port><socketType>STARTTLS</socketType>
              </outgoingServer>
            </emailProvider></clientConfig>"#;
        let published = parse_autoconfig_xml(xml, "example.org");
        assert_eq!(published.imap, vec![Endpoint::new("mail.example.org", 143, Security::StartTls)]);
        assert_eq!(published.pop3, vec![Endpoint::new("pop3.example.org", 995, Security::Tls)]);
        assert_eq!(published.smtp, vec![Endpoint::new("smtp.example.org", 587, Security::StartTls)]);
    }

    #[test]
    fn a_pop3_only_autoconfig_offers_no_imap_server() {
        let xml = r#"<incomingServer type="pop3"><hostname>pop.example.net</hostname>
            <port>995</port><socketType>SSL</socketType></incomingServer>"#;
        let published = parse_autoconfig_xml(xml, "example.net");
        assert!(published.imap.is_empty());
        assert_eq!(published.pop3.len(), 1);
    }

    #[test]
    fn srv_records_name_the_port_and_skip_absent_services() {
        assert_eq!(
            parse_srv("5 0 993 imap.example.com.", Security::Tls),
            Some((5, Endpoint::new("imap.example.com", 993, Security::Tls)))
        );
        assert_eq!(parse_srv("0 0 0 .", Security::Tls), None);
        assert_eq!(parse_srv("garbage", Security::Tls), None);
    }

    fn imap_host_for(mx: &str) -> Option<String> {
        service_for_mx(&[mx.to_string()]).and_then(|s| s.imap).map(|e| e.host)
    }

    #[test]
    fn mx_hosts_tell_hosted_and_personal_mailboxes_apart() {
        assert_eq!(imap_host_for("mxbiz1.qq.com").as_deref(), Some("imap.exmail.qq.com"));
        assert_eq!(imap_host_for("mx3.qq.com").as_deref(), Some("imap.qq.com"));
        assert_eq!(imap_host_for("mxdomain.qq.com").as_deref(), Some("imap.qq.com"));
        // Tencent's own corporate MX is not a service customers use.
        assert_eq!(imap_host_for("cloudmx.qq.com"), None);
        assert_eq!(imap_host_for("hzmx01.mxmail.netease.com").as_deref(), Some("imap.qiye.163.com"));
        assert_eq!(imap_host_for("qiye163mx01.mxmail.netease.com").as_deref(), Some("imap.qiye.163.com"));
        assert_eq!(imap_host_for("hzmx01.xmail.ntesmail.com").as_deref(), Some("imap.qiye.163.com"));
        assert_eq!(imap_host_for("vip163mx01.mxmail.netease.com").as_deref(), Some("imap.vip.163.com"));
        assert_eq!(imap_host_for("188mx01.mxmail.netease.com").as_deref(), Some("imap.188.com"));
        assert_eq!(imap_host_for("mxwcom.263xmail.com").as_deref(), Some("imap.263.net"));
        assert_eq!(imap_host_for("mx.cstnet.cn").as_deref(), Some("mail.cstnet.cn"));
        assert_eq!(
            imap_host_for("example-com.mail.protection.partner.outlook.cn").as_deref(),
            Some("partner.outlook.cn")
        );
        assert_eq!(imap_host_for("example-com.h-v1.mx.microsoft").as_deref(), Some("outlook.office365.com"));
        assert_eq!(imap_host_for("mx.zoho.com.cn").as_deref(), Some("imappro.zoho.com.cn"));
        assert_eq!(imap_host_for("mx00.ionos.co.uk").as_deref(), Some("imap.ionos.co.uk"));
        assert_eq!(
            imap_host_for("inbound-smtp.eu-west-1.amazonaws.com").as_deref(),
            Some("imap.mail.eu-west-1.awsapps.com")
        );
        assert_eq!(
            service_for_mx(&["mail.protonmail.ch".into()]).and_then(|s| s.unsupported),
            Some("proton")
        );
        // Matching is by host name suffix, not by any substring of the record.
        assert_eq!(imap_host_for("mx.notqq.com.example"), None);
        assert_eq!(imap_host_for("mx0a-001.pphosted.com"), None);
    }

    #[test]
    fn spf_and_autodiscover_point_at_mailbox_services() {
        let includes = spf_includes(&[
            "\"v=spf1 include:spf.protection.outlook.com \" \"include:sendgrid.net ~all\"".into(),
            "google-site-verification=abc".into(),
        ]);
        assert_eq!(includes, vec!["spf.protection.outlook.com", "sendgrid.net"]);
        assert_eq!(
            service_for_spf("spf.protection.outlook.com").and_then(|s| s.imap).map(|e| e.host).as_deref(),
            Some("outlook.office365.com")
        );
        assert!(service_for_spf("sendgrid.net").is_none());
        assert_eq!(
            service_for_autodiscover("autodiscover.mail.us-east-1.awsapps.com.")
                .and_then(|s| s.imap)
                .map(|e| e.host)
                .as_deref(),
            Some("imap.mail.us-east-1.awsapps.com")
        );
    }

    #[test]
    fn a_hosted_service_outranks_stale_aliases_of_the_domain() {
        let mut ev = evidence("example.com");
        ev.mx = vec!["mx1.feishu.cn".into()];
        ev.mx_service = service_for_mx(&ev.mx);
        let candidates = imap_candidates(&ev);
        assert_eq!(candidates[0].endpoint.host, "imap.feishu.cn");
        assert_eq!(candidates[0].origin, Origin::Mx);
        assert!(candidates[1..].iter().all(|c| c.rank.0 > TIER_MX));
    }

    #[test]
    fn a_self_hosted_domain_tries_its_own_names_then_its_mx_host() {
        let mut ev = evidence("example.com");
        ev.mx = vec!["radmx.example.com".into(), "mx.provider.example".into()];
        let candidates = imap_candidates(&ev);
        let names: Vec<_> = hosts(&candidates).into_iter().step_by(2).map(|(h, _)| h).collect();
        assert_eq!(
            names,
            vec![
                "imap.example.com", "mail.example.com", "pop3.example.com", "pop.example.com",
                "example.com", "radmx.example.com",
                // An unknown provider's own names come last.
                "imap.provider.example", "mail.provider.example", "mx.provider.example",
            ]
        );
    }

    #[test]
    fn subdomain_addresses_also_try_the_parent_domain() {
        let candidates = imap_candidates(&evidence("mails.example.edu.cn"));
        let names: Vec<_> = hosts(&candidates).into_iter().map(|(h, _)| h).collect();
        assert!(names.contains(&"mail.example.edu.cn"));
        assert!(names.contains(&"imap.example.edu.cn"));
        // The public suffix itself is never tried.
        assert!(!names.iter().any(|n| n.ends_with(".edu.cn") && n.split('.').count() == 3));
    }

    #[test]
    fn the_outgoing_server_comes_from_the_same_service() {
        let mut ev = evidence("example.com");
        ev.mx = vec!["mxbiz1.qq.com".into()];
        ev.mx_service = service_for_mx(&ev.mx);
        let imap = imap_candidates(&ev).remove(0);
        let smtp = smtp_candidates(&ev, Some(&imap));
        assert_eq!(smtp[0].endpoint, Endpoint::new("smtp.exmail.qq.com", 465, Security::Tls));

        // A server reached through a certificate's names brings its sibling names along.
        let chased = Candidate {
            endpoint: Endpoint::new("imaphz.qiye.163.com", 993, Security::Tls),
            origin: Origin::Own,
            rank: (TIER_OWN, 1, 1),
            chased: true,
        };
        let smtp = smtp_candidates(&evidence("example.org"), Some(&chased));
        let order: Vec<&str> = smtp.iter().map(|c| c.endpoint.host.as_str()).collect();
        let position = |host: &str| order.iter().position(|h| *h == host).unwrap();
        assert_eq!(order[0], "smtphz.qiye.163.com");
        assert!(position("smtp.qiye.163.com") < position("smtp.example.org"));
        // Coremail's implicit-TLS port is tried after the usual ones.
        let ports: Vec<u16> = smtp.iter().take(3).map(|c| c.endpoint.port).collect();
        assert_eq!(ports, vec![465, 587, 994]);
    }

    #[test]
    fn the_outgoing_server_never_comes_from_an_unrelated_hint() {
        let mut ev = evidence("example.com.br");
        ev.autoconfig.imap = vec![Endpoint::new("imap.example.com.br", 993, Security::Tls)];
        ev.hints = vec![submission("outlook.office365.com", "smtp.office365.com")];
        let imap = imap_candidates(&ev).remove(0);
        assert_eq!(imap.origin, Origin::Autoconfig);
        let smtp = smtp_candidates(&ev, Some(&imap));
        assert!(smtp.iter().all(|c| !c.endpoint.host.ends_with("office365.com")));
        // Without a chosen incoming server, the hint's server stays available.
        assert!(smtp_candidates(&ev, None).iter().any(|c| c.endpoint.host == "smtp.office365.com"));
    }

    #[test]
    fn sibling_names_follow_the_incoming_server() {
        assert_eq!(sibling_hosts("imap.exmail.qq.com"), vec!["smtp.exmail.qq.com", "imap.exmail.qq.com"]);
        assert_eq!(sibling_hosts("pop3.example.com"), vec!["smtp.example.com", "pop3.example.com"]);
        assert_eq!(sibling_hosts("mail.example.com"), vec!["mail.example.com"]);
    }

    #[test]
    fn certificate_names_lead_to_the_real_server() {
        let probed = Endpoint::new("imap.example.com", 993, Security::Tls);
        let chased = chase(
            Protocol::Imap,
            &probed,
            &["*.exmail.qq.com".into(), "exmail.qq.com".into(), "imap.example.com".into()],
            &[],
        );
        let names: Vec<_> = chased.iter().map(|e| e.host.as_str()).collect();
        assert_eq!(names, vec!["imap.exmail.qq.com", "mail.exmail.qq.com", "exmail.qq.com"]);
        assert!(chased.iter().all(|e| e.port == 993 && e.security == Security::Tls));
        // Wildcards directly under a public suffix are not expanded.
        assert!(chase(Protocol::Imap, &probed, &["*.com".into()], &[]).is_empty());
    }

    #[test]
    fn an_alias_covered_by_the_certificate_is_tried_first() {
        let probed = Endpoint::new("pop.example.edu", 993, Security::Tls);
        let chased = chase(
            Protocol::Imap,
            &probed,
            &["*.mailhost.example".into()],
            &["cluster-7.mailhost.example".into(), "edge.cdn.example".into()],
        );
        let names: Vec<_> = chased.iter().map(|e| e.host.as_str()).collect();
        // The alias the certificate covers, then IMAP names before the probed POP name.
        assert_eq!(
            names,
            vec!["cluster-7.mailhost.example", "imap.mailhost.example", "mail.mailhost.example", "pop.mailhost.example"]
        );
        // An alias named for POP ranks after the IMAP names.
        let chased = chase(Protocol::Imap, &probed, &["*.mailhost.example".into()], &["pop.mailhost.example".into()]);
        assert_eq!(chased[0].host, "imap.mailhost.example");
    }

    #[test]
    fn failed_handshakes_are_classified() {
        use rustls::{AlertDescription, CertificateError};
        let wrap = |error: rustls::Error| std::io::Error::new(std::io::ErrorKind::InvalidData, error);
        assert_eq!(
            certificate_outcome(&wrap(rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer))),
            Some(Outcome::Untrusted)
        );
        assert_eq!(
            certificate_outcome(&wrap(rustls::Error::AlertReceived(AlertDescription::HandshakeFailure))),
            Some(Outcome::Outdated)
        );
        assert_eq!(
            certificate_outcome(&wrap(rustls::Error::InvalidCertificate(CertificateError::NotValidForName))),
            Some(Outcome::WrongName(Vec::new()))
        );
        assert_eq!(certificate_outcome(&std::io::Error::from(std::io::ErrorKind::UnexpectedEof)), None);
    }

    #[test]
    fn coremail_cloud_customers_use_their_own_names_and_ignore_hints() {
        let mut ev = evidence("example.edu.cn");
        ev.mx = vec!["mx-example-edu-cn.icoremail.net".into()];
        ev.mx_service = service_for_mx(&ev.mx);
        assert!(ev.mx_service.as_ref().is_some_and(|s| s.fallback && s.unsupported.is_none()));
        assert!(ev.unknown_third_party_mx().is_empty());
        let candidates = imap_candidates(&ev);
        assert_eq!(candidates[0].endpoint.host, "imap.example.edu.cn");
        // The shared servers come last.
        let last = candidates.last().unwrap();
        assert_eq!((last.endpoint.host.as_str(), last.origin, last.rank.0), ("imap.icoremail.net", Origin::Mx, TIER_GUESS));
        assert!(candidates[..candidates.len() - 1].iter().all(|c| c.origin == Origin::Own));
    }

    #[test]
    fn alias_targets_follow_the_name_that_points_at_them() {
        let mut ev = evidence("example.com");
        ev.aliases = vec![("pop3.example.com".into(), vec!["p405a.mailhost.example".into()])];
        let names: Vec<_> = imap_candidates(&ev).into_iter().map(|c| c.endpoint.host).collect();
        let pop3 = names.iter().position(|h| h == "pop3.example.com").unwrap();
        assert_eq!(names[pop3 + 2], "p405a.mailhost.example");

        // A POP-named target brings the service's IMAP name along, ahead of itself.
        ev.aliases = vec![("pop.example.com".into(), vec!["pop.qiye.mailhost.example".into()])];
        let names: Vec<_> = imap_candidates(&ev).into_iter().map(|c| c.endpoint.host).collect();
        let pop = names.iter().position(|h| h == "pop.example.com").unwrap();
        assert_eq!(names[pop + 2], "imap.qiye.mailhost.example");
        assert_eq!(names[pop + 4], "pop.qiye.mailhost.example");
    }

    #[test]
    fn certificate_names_are_read_from_the_tls_error() {
        assert_eq!(presented_dns_name("DnsName(\"*.qiye.163.com\")").as_deref(), Some("*.qiye.163.com"));
        assert_eq!(presented_dns_name("imap.example.com").as_deref(), Some("imap.example.com"));
        assert_eq!(presented_dns_name("IpAddress(192.0.2.1)"), None);
    }

    #[test]
    fn known_servers_name_their_sign_in_option() {
        let mut exmail = unresolved("imap.exmail.qq.com".into(), String::new(), "mx");
        annotate_provider(&mut exmail);
        assert_eq!(exmail.provider, Some(ProviderKind::ExmailQq));
        assert!(exmail.needs_imap_id);
        let mut qiye = unresolved("imap.qiye.163.com".into(), String::new(), "mx");
        annotate_provider(&mut qiye);
        assert_eq!(qiye.provider, None);
        assert!(qiye.needs_imap_id);
        let mut own = unresolved("mail.example.com".into(), String::new(), "probe");
        annotate_provider(&mut own);
        assert!(!own.needs_imap_id);
    }

    #[test]
    fn greetings_identify_the_protocol() {
        assert!(greets_as(Protocol::Imap, "* OK IMAP4 ready\r\n"));
        assert!(!greets_as(Protocol::Imap, "+OK POP3 ready\r\n"));
        assert!(greets_as(Protocol::Pop3, "+OK POP3 ready\r\n"));
        assert!(!greets_as(Protocol::Pop3, "* OK IMAP4 ready\r\n"));
        assert!(!greets_as(Protocol::Pop3, "+OKAY not a POP3 status\r\n"));
    }

    #[test]
    fn mail_domains_are_normalised_and_validated() {
        assert_eq!(mail_domain(" someone@Example.COM. ").as_deref(), Some("example.com"));
        assert_eq!(mail_domain("someone@例子.测试").as_deref(), Some("xn--fsqu00a.xn--0zwm56d"));
        assert_eq!(mail_domain("someone@localhost"), None);
        assert_eq!(mail_domain("someone@127.0.0.1"), None);
        assert_eq!(mail_domain("someone@exa mple.com"), None);
        assert_eq!(mail_domain("no-at-sign"), None);
    }

    async fn serve_once(greeting: &'static [u8]) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let _ = socket.write_all(greeting).await;
                let mut buffer = [0u8; 256];
                let _ = socket.read(&mut buffer).await;
            }
        });
        port
    }

    fn candidate(host: &str, port: u16, security: Security, order: u16) -> Candidate {
        Candidate {
            endpoint: Endpoint::new(host, port, security),
            origin: Origin::Own,
            rank: (TIER_OWN, order, 0),
            chased: false,
        }
    }

    #[tokio::test]
    async fn plain_probes_tell_imap_and_pop3_servers_apart() {
        let pop3 = serve_once(b"+OK POP3 ready\r\n").await;
        assert_eq!(probe(Via::General, Protocol::Pop3, &Endpoint::new("localhost", pop3, Security::StartTls)).await, Outcome::Greets);
        let pop3 = serve_once(b"+OK POP3 ready\r\n").await;
        assert_eq!(probe(Via::General, Protocol::Imap, &Endpoint::new("localhost", pop3, Security::StartTls)).await, Outcome::Silent);
        // An IMAP server without STARTTLS answers, but cannot be used.
        let imap = serve_once(b"* OK IMAP4 ready\r\n").await;
        assert_eq!(probe(Via::General, Protocol::Imap, &Endpoint::new("localhost", imap, Security::StartTls)).await, Outcome::Greets);
    }

    #[tokio::test]
    async fn discovery_keeps_pop3_and_smtp_endpoints_separate() {
        let smtp = serve_once(b"220 fixture.example.test ESMTP ready\r\n").await;
        let smtp = Endpoint::new("localhost", smtp, Security::StartTls);
        assert_eq!(probe(Via::General, Protocol::Pop3, &smtp).await, Outcome::Silent);

        let pop3 = serve_once(b"+OK POP3 ready\r\n").await;
        let pop3 = Endpoint::new("localhost", pop3, Security::StartTls);
        assert_eq!(probe(Via::General, Protocol::Smtp, &pop3).await, Outcome::Silent);
    }

    #[tokio::test]
    async fn an_imap_server_that_answers_rules_out_pop3_only() {
        let imap = serve_once(b"* OK IMAP4 ready\r\n").await;
        let resolution = resolve(Protocol::Imap, vec![candidate("localhost", imap, Security::StartTls, 1)], Net::new(Via::General)).await;
        assert!(resolution.best.is_none());
        assert!(resolution.answered.is_some(), "an IMAP greeting counts even without encryption");
    }

    #[tokio::test]
    async fn the_highest_ranked_answer_wins() {
        let closed = candidate("localhost", 9, Security::StartTls, 1);
        let pop3 = serve_once(b"+OK ready\r\n").await;
        let reachable = candidate("localhost", pop3, Security::StartTls, 2);
        let resolution = resolve(Protocol::Pop3, vec![closed, reachable.clone()], Net::new(Via::General)).await;
        assert_eq!(resolution.answered, Some(reachable));
    }

    /// Probes one real server: `WAFT_PROBE=imap:host:993 cargo test probes_a_live_server
    /// -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "contacts a real mail server"]
    async fn probes_a_live_server() {
        let Ok(target) = std::env::var("WAFT_PROBE") else {
            return;
        };
        let mut parts = target.split(':');
        let protocol = match parts.next() {
            Some("pop3") => Protocol::Pop3,
            Some("smtp") => Protocol::Smtp,
            _ => Protocol::Imap,
        };
        let host = parts.next().unwrap().to_string();
        let port: u16 = parts.next().unwrap().parse().unwrap();
        let security = if matches!(port, 993 | 995 | 465) { Security::Tls } else { Security::StartTls };
        let endpoint = Endpoint::new(host.clone(), port, security);
        if let Ok(Ok(tcp)) = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port))).await {
            if security == Security::Tls {
                match tls_handshake(&host, tcp).await {
                    Ok(_) => println!("handshake ok"),
                    Err(error) => println!(
                        "handshake error: kind={:?} inner={:?} classified={:?}",
                        error.kind(),
                        error.get_ref(),
                        certificate_outcome(&error)
                    ),
                }
            }
        }
        println!("outcome: {:?}", probe(Via::General, protocol, &endpoint).await);
    }

    /// Runs detection against a real domain: `WAFT_DISCOVERY_EMAIL=someone@example.com
    /// cargo test discovers_a_live_domain -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "contacts real mail servers"]
    async fn discovers_a_live_domain() {
        let Ok(email) = std::env::var("WAFT_DISCOVERY_EMAIL") else {
            return;
        };
        let started = std::time::Instant::now();
        let (result, evidence) = discover(Via::General, &email).await;
        println!("{result:#?}\n{evidence:#?}\ntook {:?}", started.elapsed());
    }

    /// Runs detection over a list of domains and writes one tab-separated row per domain:
    /// `WAFT_DISCOVERY_LIST=domains.tsv WAFT_DISCOVERY_OUT=report.tsv cargo test
    /// survey_domains -- --ignored --nocapture`. List lines are `category<TAB>domain`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    #[ignore = "contacts real mail servers"]
    async fn survey_domains() {
        let (Ok(list), Ok(out)) = (std::env::var("WAFT_DISCOVERY_LIST"), std::env::var("WAFT_DISCOVERY_OUT")) else {
            return;
        };
        let jobs = std::env::var("WAFT_DISCOVERY_JOBS").ok().and_then(|j| j.parse().ok()).unwrap_or(6);
        let entries: Vec<(String, String)> = std::fs::read_to_string(list)
            .unwrap()
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .filter_map(|line| {
                let (category, domain) = line.split_once('\t')?;
                Some((category.trim().to_string(), domain.trim().to_string()))
            })
            .collect();
        let total = entries.len();
        let rows: Vec<String> = futures::stream::iter(entries.into_iter().enumerate())
            .map(|(index, (category, domain))| async move {
                let started = std::time::Instant::now();
                let (result, evidence) = discover(Via::General, &format!("probe@{domain}")).await;
                let seconds = started.elapsed().as_secs_f64();
                eprintln!("[{}/{total}] {domain} {} {:.1}s", index + 1, result.source, seconds);
                [
                    category,
                    domain,
                    evidence.mx.join(","),
                    result.source,
                    format!("{}:{}", result.imap_host, result.imap_port),
                    result.imap_verified.to_string(),
                    format!("{}:{}:{}", result.smtp_host, result.smtp_port, result.smtp_tls),
                    result.smtp_verified.to_string(),
                    result.pop3_only.to_string(),
                    result.pop3_host.unwrap_or_default(),
                    format!("{seconds:.1}"),
                    result.provider.map(|p| p.as_str().to_string()).unwrap_or_default(),
                    result.needs_imap_id.to_string(),
                    result.tls_problem.unwrap_or_default(),
                    result.unsupported.unwrap_or_default(),
                ]
                .join("\t")
            })
            .buffer_unordered(jobs)
            .collect()
            .await;
        let header = "category\tdomain\tmx\tsource\timap\timap_ok\tsmtp\tsmtp_ok\tpop3_only\tpop3\tseconds\tprovider\tneeds_id\ttls_problem\tunsupported";
        std::fs::write(out, format!("{header}\n{}\n", rows.join("\n"))).unwrap();
    }
}
