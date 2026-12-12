use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Local, Profiles, Stored};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Choice {
    Local,
    Cloud,
}

pub(crate) type Choices = BTreeMap<String, Choice>;

#[derive(Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(super) enum Action {
    Upload,
    Import,
    Update,
    StopSharing,
    Conflict,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Item {
    pub id: String,
    pub email: String,
    pub action: Action,
    pub keep_local_server: bool,
    pub local: Option<Version>,
    pub cloud: Option<Version>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Version {
    pub display_name: String,
    pub alias: String,
    pub group: String,
    pub color: String,
    pub signature: String,
    pub incoming: Option<String>,
    pub outgoing: Option<String>,
}

impl From<&super::Profile> for Version {
    fn from(profile: &super::Profile) -> Self {
        let server = profile.server.as_ref();
        Self {
            display_name: profile.display_name.clone(),
            alias: profile.organization.alias.clone(),
            group: profile.organization.group.clone(),
            color: profile.color.clone(),
            signature: profile.signature.clone(),
            incoming: server.map(|s| match &s.pop3 {
                Some(pop3) => format!("{}:{}", pop3.host, pop3.port),
                None => format!("{}:{}", s.imap_host, s.imap_port),
            }),
            outgoing: server.filter(|s| !s.receive_only).map(|s| format!("{}:{}", s.smtp_host, s.smtp_port)),
        }
    }
}

pub(super) struct Plan {
    pub profiles: Profiles,
    pub items: Vec<Item>,
}

impl Plan {
    pub fn unresolved(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.action == Action::Conflict)
    }
}

pub(super) fn build(
    old: Option<&Stored>,
    local: &Local,
    remote: &Profiles,
    choices: &Choices,
) -> Plan {
    let mut keys: BTreeSet<&String> = local.keys().chain(remote.keys()).collect();
    if let Some(state) = old {
        keys.extend(state.local.keys());
        keys.extend(state.remote.profiles.keys());
    }
    let mut profiles = Profiles::new();
    let mut items = Vec::new();
    for id in keys {
        let device = local.get(id).map(|account| &account.profile);
        let cloud = remote.get(id);
        let prev_local = old.and_then(|state| state.local.get(id));
        let prev_cloud = old.and_then(|state| state.remote.profiles.get(id));
        let local_changed = device != prev_local;
        let cloud_changed = cloud != prev_cloud;
        let mut upload = device.cloned();
        // An unrelated edit must not republish a server address kept only on this device.
        if let (Some(upload), Some(prev_local), Some(prev_cloud)) =
            (&mut upload, prev_local, prev_cloud)
        {
            if upload.server == prev_local.server {
                upload.server = prev_cloud.server.clone();
            }
            if upload.gmail_client_id == prev_local.gmail_client_id {
                upload.gmail_client_id = prev_cloud.gmail_client_id.clone();
            }
        }
        let upload = upload.as_ref();
        let conflict = local_changed && cloud_changed && upload != cloud;
        let unresolved = conflict && !choices.contains_key(id);
        let chosen = if conflict {
            match choices.get(id) {
                Some(Choice::Local) => upload,
                _ => cloud,
            }
        } else if local_changed {
            upload
        } else {
            cloud
        };
        if let Some(profile) = chosen {
            profiles.insert(id.clone(), profile.clone());
        }
        let keep_local_server =
            matches!((device, chosen), (Some(a), Some(b)) if a.server != b.server);
        let action = if unresolved {
            Some(Action::Conflict)
        } else if chosen != cloud {
            Some(if chosen.is_some() {
                Action::Upload
            } else {
                Action::StopSharing
            })
        } else {
            match (device, chosen) {
                (None, Some(_)) => Some(Action::Import),
                (Some(a), Some(b)) if a != b && (cloud_changed || local_changed) => {
                    Some(Action::Update)
                }
                (Some(_), None) if cloud_changed => Some(Action::StopSharing),
                _ => None,
            }
        };
        if let (Some(action), Some(profile)) = (action, device.or(cloud).or(prev_cloud)) {
            items.push(Item {
                id: id.clone(),
                email: profile.email.clone(),
                action,
                keep_local_server,
                local: if unresolved {
                    upload.map(Version::from)
                } else {
                    None
                },
                cloud: if unresolved {
                    cloud.map(Version::from)
                } else {
                    None
                },
            });
        }
    }
    Plan { profiles, items }
}
