pub mod discovery;
pub mod domain_icon;
pub mod presets;

// The Tauri add-account dialog offers app passwords only. Existing Google
// authorizations keep using their saved client IDs for refresh and reauthorization.
pub(crate) fn new_gmail_oauth_enabled() -> bool {
    false
}
