//! What the reader's devices share through iCloud: mailboxes with their sign-ins, settings,
//! templates, to-dos and AI services.

use super::Work::{Later, Now};
use super::{later, Methods};
use crate::params::json;

pub const METHODS: Methods = &[
    ("icloud_status", Now(|core, _| json(core.icloud_status()))),
    ("turn_on_icloud", Later(|core, _| later(core.turn_on_icloud()))),
    ("turn_off_icloud", Later(|core, p| later(core.turn_off_icloud(p.flag("erase")?)))),
    ("upload_to_icloud", Later(|core, _| later(core.upload_to_icloud()))),
    ("sync_icloud", Later(|core, _| later(core.sync_icloud()))),
];
