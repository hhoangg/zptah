//! The messages waiting in a conversation's queue as a paired device sees them
//! (capability `messageQueue`), and what it may do with one. A session's queue
//! is its follow-up queue, a Mono chat's is its outbox. Which of edit, remove
//! and send now an item offers is the desktop's own rule, so a device never
//! does what the desktop's queue cannot.
//!
//! A message keeps its id; [`version`] changes with anything the device was
//! shown, so a change never lands on words the device has not seen.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;

/// The most characters of an attachment's name sent to a device.
const MAX_NAME: usize = 120;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Queue {
    /// Nothing is sent until the queue is resumed, or a message is sent now.
    pub paused: bool,
    pub items: Vec<Item>,
}

/// A file of a queued message: its name and kind, never its path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Attachment {
    pub name: String,
    pub kind: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub version: String,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// `plan`, `operator` or `orchestrator`, for a message that starts in that mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// The app's own message (not the user's words); `text` only names what it is.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub internal: bool,
    /// The last try failed. The reason stays on the desktop: it may name local paths.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// The provider is taking it now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sending: bool,
    pub can_edit: bool,
    pub can_remove: bool,
    pub can_send: bool,
}

/// What a change to one queued message does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Edit(String),
    Remove,
    Send,
}

/// How a change ended. Only `done` changed anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Done,
    /// The message is not the one the device showed any more.
    Changed,
    /// The provider has it, or is taking it now.
    AlreadySent,
    /// Removed, or never in this queue.
    Gone,
    /// The desktop offers no such action on this message now.
    Unavailable,
}

/// The fingerprint of what a device is shown of a message.
pub fn version<P: AsRef<Path>>(text: &str, files: &[P], mode: Option<&str>) -> String {
    let mut hash = Sha256::new();
    // Each part is preceded by its length, so no two messages hash alike.
    let mut part = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    part(text.as_bytes());
    part(mode.unwrap_or_default().as_bytes());
    for file in files {
        part(name(file.as_ref()).as_bytes());
    }
    hash.finalize()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().chars().take(MAX_NAME).collect())
        .unwrap_or_else(|| "file".into())
}

pub fn attachment<P: AsRef<Path>>(path: P) -> Attachment {
    let path = path.as_ref();
    let image = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        });
    Attachment {
        name: name(path),
        kind: if image { "image" } else { "file" },
    }
}

/// How a change to `found`, the message the device saw as version `seen`, ends.
pub fn judge(found: Option<&Item>, seen: &str, action: &Action) -> Outcome {
    let Some(item) = found else {
        return Outcome::Gone;
    };
    if item.sending {
        return Outcome::AlreadySent;
    }
    if item.version != seen {
        return Outcome::Changed;
    }
    let allowed = match action {
        Action::Edit(_) => item.can_edit,
        Action::Remove => item.can_remove,
        Action::Send => item.can_send,
    };
    if allowed {
        Outcome::Done
    } else {
        Outcome::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(version: &str) -> Item {
        Item {
            id: "m".into(),
            version: version.into(),
            text: "hi".into(),
            attachments: Vec::new(),
            mode: None,
            internal: false,
            failed: false,
            sending: false,
            can_edit: true,
            can_remove: true,
            can_send: false,
        }
    }

    #[test]
    fn a_version_follows_everything_a_device_is_shown() {
        let none: [&str; 0] = [];
        let base = version("hi", &none, None);
        assert_eq!(base, version("hi", &none, None));
        assert_ne!(base, version("hi!", &none, None));
        assert_ne!(base, version("hi", &none, Some("plan")));
        assert_ne!(base, version("hi", &["/a/photo.png"], None));
        // Retaining a file moves it and keeps its name.
        assert_eq!(
            version("hi", &["/a/photo.png"], None),
            version("hi", &["/b/c/photo.png"], None)
        );
    }

    #[test]
    fn an_attachment_is_only_a_name_and_a_kind() {
        let dir = std::env::temp_dir().join("private");
        assert_eq!(
            serde_json::to_value(attachment(dir.join("Photo.PNG"))).unwrap(),
            json!({"name": "Photo.PNG", "kind": "image"})
        );
        assert_eq!(attachment(dir.join("notes.pdf")).kind, "file");
    }

    #[test]
    fn a_change_is_judged_on_the_message_the_device_saw() {
        let edit = Action::Edit("new".into());
        assert_eq!(judge(None, "v", &edit), Outcome::Gone);
        assert_eq!(judge(Some(&item("v")), "old", &edit), Outcome::Changed);
        assert_eq!(judge(Some(&item("v")), "v", &edit), Outcome::Done);
        assert_eq!(
            judge(Some(&item("v")), "v", &Action::Send),
            Outcome::Unavailable
        );
        let mut sending = item("v");
        sending.sending = true;
        assert_eq!(judge(Some(&sending), "old", &edit), Outcome::AlreadySent);
        assert_eq!(
            serde_json::to_value(Outcome::AlreadySent).unwrap(),
            json!("alreadySent")
        );
    }
}
