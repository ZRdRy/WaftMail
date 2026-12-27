//! The fictional mailbox of Debug builds (`"demo": true`), made of `mobile/ios/Fixtures`.
//!
//! It is read, changed, searched and written to by the real mail code. The methods here stand in
//! for those that talk to a mail server or another service, so nothing reaches the network.

use waftmail_core::{Core, CredentialStore};

use crate::methods::Methods;
use crate::methods::Work::Now;
use crate::params::{json, Failure};

mod answers;
mod fixtures;
mod icloud;
mod letters;
mod servers;
mod webdav;

pub struct Demo;

impl Demo {
    /// Fills the empty mailbox and starts what sends its mail. `kind` of device: `iphone` or `ipad`.
    pub fn open(core: &Core, kind: &str) -> Result<Self, Failure> {
        icloud::open_on(kind);
        core.start_account_sync(CredentialStore::Memory, false)?;
        letters::fill(core)?;
        answers::set_up(core)?;
        core.start_sample_mail();
        Ok(Self)
    }

    /// Changes reach the server the moment they are made.
    pub fn after_call(&self, core: &Core) {
        let _ = core.accept_sample_changes();
    }
}

/// Looked up before the real ones while the demo is open.
pub const AREAS: &[Methods] = &[
    &[
        // Delivers the next letter that is on its way.
        ("demo_receive", Now(|core, _| json(letters::receive_next(core)?))),
    ],
    answers::METHODS,
    icloud::METHODS,
    servers::METHODS,
    webdav::METHODS,
];

#[cfg(test)]
mod tests {
    use crate::methods::{Work, AREAS};

    /// Methods that ask a server only for what the fictional mailbox has already.
    const HAS_IT_ALL: &[&str] = &[
        "load_message_body",
        "load_inline_images",
        "open_attachment",
        "save_attachment_to_downloads",
        "prepare_forward_attachments",
        "edit_draft_with_attachments",
        "remove_account",
    ];
    /// Methods that answer at once and leave a pass over the mail to an AI service.
    const LEAVE_A_PASS: &[&str] = &["save_decision_config", "decision_retry", "decision_backfill"];

    #[test]
    fn no_method_reaches_the_network() {
        let stand_ins: Vec<_> = super::AREAS.iter().flat_map(|area| area.iter()).map(|(name, _)| *name).collect();
        for (name, work) in AREAS.iter().flat_map(|area| area.iter()) {
            let asks_a_server = !matches!(work, Work::Now(_)) && !HAS_IT_ALL.contains(name);
            assert!(stand_ins.contains(name) || !asks_a_server && !LEAVE_A_PASS.contains(name), "{name}");
        }
    }
}
