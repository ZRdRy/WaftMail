//! The address book.

use serde_json::json;
use waftmail_core::ContactImport;

use super::Methods;
use super::Work::Now;
use crate::params::{json, Answer};

pub const METHODS: Methods = &[
    ("suggest_contacts", Now(|core, p| json(core.suggest_contacts(&p.text("query")?)?))),
    ("preview_contact_import", Now(|core, p| counts(core.preview_contact_import(&p.text("content")?)?))),
    ("import_contacts_csv", Now(|core, p| counts(core.import_contacts_csv(&p.text("content")?)?))),
    // The text of the CSV file, with the byte order mark spreadsheets need.
    (
        "export_contacts_csv",
        Now(|core, _| json(String::from_utf8(core.export_contacts_csv()?).map_err(|e| e.to_string())?)),
    ),
];

fn counts(import: ContactImport) -> Answer {
    Ok(json!({ "added": import.added, "duplicates": import.duplicates, "invalid": import.invalid }))
}
