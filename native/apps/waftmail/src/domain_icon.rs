//! `src/lib/domainIcon.ts`: the website icon of an account on its own mail domain, which
//! `DomainIcon` (ProviderIcon.tsx) draws in place of the domain's initial.
//!
//! One request per mail domain per session, shared by every window: the answer (an icon or
//! none) is kept for the rest of the run, and a domain already asked for is not asked again
//! while its answer is on its way. The backend keeps the icons on disk (waftmail-core's
//! `Core::domain_icon`, the desktop's `get_domain_icon`: the site's own icon, no icon
//! service, 30 days; a site without one is asked again after 3 days). While an icon is loading,
//! and when there is none, [`crate::compose::mailbox_icon`] draws the initial on the account's
//! colour, as `DomainIcon` does.
//!
//! As in the desktop, no setting turns this off (the remote-picture settings are about mail
//! bodies). It is only asked for where the mail code runs, which reaches the network anyway:
//! the sample mailboxes (no data directory, or `--seed`) never ask.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use gpui::{App, Image, ImageFormat};

#[derive(Default)]
struct Icons {
    /// `resolved`: each domain's icon, or `None` for a domain without one.
    resolved: HashMap<String, Option<Arc<Image>>>,
    /// `pending`: the domains asked for whose answer hasn't come back.
    pending: HashSet<String>,
}

static ICONS: LazyLock<Mutex<Icons>> = LazyLock::new(Default::default);

fn icons() -> std::sync::MutexGuard<'static, Icons> {
    ICONS.lock().unwrap_or_else(|e| e.into_inner())
}

/// `mailDomain`: the address's domain, lowercased, without a trailing dot; `None` for an
/// address without `@` or a domain without a dot.
pub fn mail_domain(email: &str) -> Option<String> {
    let at = email.rfind('@')?;
    let domain = email[at + 1..].trim().to_lowercase();
    let domain = domain.strip_suffix('.').unwrap_or(&domain);
    domain.contains('.').then(|| domain.to_owned())
}

/// `useDomainIcon`: the icon of the address's domain, or `None` while it loads or when the
/// domain has none.
pub fn icon(email: &str) -> Option<Arc<Image>> {
    let domain = mail_domain(email)?;
    icons().resolved.get(&domain).cloned().flatten()
}

/// Whether the address's domain has been answered (an icon or none) in this session.
pub fn resolved(email: &str) -> bool {
    mail_domain(email).is_some_and(|domain| icons().resolved.contains_key(&domain))
}

/// `loadDomainIcon`: asks for the address's domain icon once per session, where the mail
/// code runs; every window is drawn again when it comes back.
pub fn load(email: &str, core: Option<&waftmail_core::Core>, cx: &mut App) {
    let Some(core) = core.filter(|c| c.mail_started()) else { return };
    let Some(domain) = mail_domain(email) else { return };
    {
        let mut icons = icons();
        if icons.resolved.contains_key(&domain) || !icons.pending.insert(domain.clone()) {
            return;
        }
    }
    let fetch = core.domain_icon(&domain);
    cx.spawn(async move |cx| {
        let png = fetch.await;
        let image = png.map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
        // `--demo domain-icon-e2e` (tests/domain_icon_e2e.rs) reads what each domain got.
        if std::env::var_os("WAFT_DOMAIN_ICON_LOG").is_some() {
            println!("[domain-icon] {domain}: {}", if image.is_some() { "icon" } else { "none" });
        }
        {
            let mut icons = icons();
            icons.pending.remove(&domain);
            icons.resolved.insert(domain, image);
        }
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

/// `loadDomainIcon` for every mailbox on its own domain (`customImap`), as the sidebar does
/// up front so the account menu opens with the icons in place.
pub fn load_for_accounts<'a>(accounts: impl IntoIterator<Item = (&'a str, &'a str)>, core: Option<&waftmail_core::Core>, cx: &mut App) {
    for (provider, email) in accounts {
        if provider == "customImap" {
            load(email, core, cx);
        }
    }
}

/// The initial `DomainIcon` draws without an icon: the domain's first letter (after `www.`
/// or `mail.`), upper-cased, or `@`.
pub fn initial(email: &str) -> String {
    let source = mail_domain(email).unwrap_or_else(|| email.to_owned());
    let stripped = source.strip_prefix("www.").or_else(|| source.strip_prefix("mail.")).unwrap_or(&source);
    stripped.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "@".into())
}

/// `--demo domain-icon-e2e` (tests/domain_icon_e2e.rs): waits until every address in
/// `emails` has its answer, prints what each shows (`icon` or `letter`), and exits.
pub fn report_when_resolved<V: 'static>(emails: Vec<String>, window: &mut gpui::Window, cx: &mut gpui::Context<V>) {
    cx.spawn_in(window, async move |_, cx| {
        let started = std::time::Instant::now();
        while !emails.iter().all(|email| resolved(email)) && started.elapsed() < std::time::Duration::from_secs(60) {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
        }
        for email in &emails {
            let shown = if icon(email).is_some() {
                "icon"
            } else if resolved(email) {
                "letter"
            } else {
                "unanswered"
            };
            println!("[domain-icon] {email}: {shown}");
        }
        // One more frame with the icons drawn, then done.
        cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
        std::process::exit(if emails.iter().all(|email| resolved(email)) { 0 } else { 1 });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_and_initials_as_the_app_reads_them() {
        assert_eq!(mail_domain("Alex@Lumen.Example").as_deref(), Some("lumen.example"));
        assert_eq!(mail_domain("a@b@mail.example.org.").as_deref(), Some("mail.example.org"));
        assert_eq!(mail_domain("someone@localhost"), None);
        assert_eq!(mail_domain("no-at-sign"), None);
        assert_eq!(initial("alex@lumen.example"), "L");
        assert_eq!(initial("ops@mail.example.org"), "E");
        assert_eq!(initial("web@www.zeta.example"), "Z");
        // No domain with a dot: the address itself, as `(domain ?? email)` does.
        assert_eq!(initial("root@localhost"), "R");
        assert_eq!(initial(""), "@");
    }

    #[test]
    fn nothing_is_shown_for_a_domain_not_answered_yet() {
        assert!(icon("x@not-asked.example").is_none());
        assert!(!resolved("x@not-asked.example"));
        icons().resolved.insert("answered.example".into(), None);
        assert!(resolved("y@answered.example") && icon("y@answered.example").is_none());
    }
}
