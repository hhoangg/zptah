//! The app methods this client may send, checked against web/protocol/methods.json (the same registry the
//! desktop's web link allow-list is generated from). The desktop enforces grants and classes itself; this list
//! only keeps the iOS app from sending anything the PWA does not (H-03: no new remote access).

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The registry, compiled in so a protocol change that drops a method fails the tests.
pub const METHODS_JSON: &str = include_str!("../../../web/protocol/methods.json");

/// Methods the iOS app may send, by part of the plan. Each must exist in methods.json with an allowed class.
pub const APP_METHODS: &[&str] = &[
    // Phase 2: the main screens.
    "workspace.list",
    "sessions.list",
    "conversation.read",
    "conversation.watch",
    "conversation.send",
    "session.cancel",
    "session.answerApproval",
    "session.answerQuestion",
    // 3.2 and 3.3: pairing and computers. The rest of those parts goes to the Worker API, not over the link.
    "device.selection",
    "host.health",
    // 3.4: the transcript.
    "conversation.older",
    "chat.mentionedFile",
    "file.prepare",
    "visual.dispatch",
    "mono.document",
    "mono.file",
    "mono.emoji",
    // 3.5: the composer.
    "commands.list",
    "commands.run",
    "models.list",
    "accounts.usage",
    "session.configure",
    "session.resumeUsage",
    "session.resumeUsageAtReset",
    "sessions.handoff",
    "cloud.resume",
    // 3.6: Monos. `mono.delete` and `mono.saveFile` are denied to the web, so the app has neither.
    "mono.create",
    "mono.update",
    "mono.reset",
    "mono.profile",
    "mono.runAction",
    "mono.board",
    "mono.boardUpdate",
    "mono.actionLog",
    "mono.browserSettings",
    "mono.browserUpdate",
    // 3.7: Chief.
    "chief.profile",
    "chief.update",
    "chief.machines",
    "chief.proposals",
    "chief.proposal.send",
    "chief.proposal.edit",
    "chief.proposal.cancel",
    // 3.8: approvals and questions.
    "session.keepQuestionOpen",
    "mono.browserApprovals",
    "mono.answerBrowserApproval",
    // 3.9: sessions.
    "session.start",
    "session.rename",
    "session.archive",
    "session.delete",
    "project.worktrees",
    "cloud.startOptions",
    "folder.create",
    "folder.rename",
    "folder.move",
    "folder.delete",
];

/// Classes a web device may use. `denied`, `unsupportedWeb` and `terminal` (needs a passkey ticket) are not sent.
pub const ALLOWED_CLASSES: &[&str] = &["read", "control", "param"];

#[derive(Deserialize)]
struct Registry {
    methods: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    class: String,
}

fn registry() -> &'static HashMap<String, String> {
    static REGISTRY: OnceLock<HashMap<String, String>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let parsed: Registry = serde_json::from_str(METHODS_JSON).expect("methods.json parses");
        parsed
            .methods
            .into_iter()
            .map(|e| (e.name, e.class))
            .collect()
    })
}

/// The class of `method` in methods.json.
pub fn method_class(method: &str) -> Option<&'static str> {
    registry().get(method).map(String::as_str)
}

/// True when this client may send `method`.
pub fn is_allowed(method: &str) -> bool {
    APP_METHODS.contains(&method)
        && method_class(method).is_some_and(|class| ALLOWED_CLASSES.contains(&class))
}

/// True for a call that changes something. Its command id is kept for the user's retry, so that the desktop answers the
/// repeat from its receipts. A read gets a new id every time: a receipt would answer it with old data.
pub fn keeps_command_id(method: &str) -> bool {
    method_class(method) == Some("control") || method == "session.start"
}

/// Methods answered as a stream (`watch: true` in the envelope).
pub fn is_watch(method: &str) -> bool {
    method == "conversation.watch"
}

/// Request timeout: `REQUEST_TIMEOUT_MS` (35 s) or the larger per-method value of limits.ts.
pub fn request_timeout_ms(method: &str) -> u64 {
    match method {
        "file.prepare" => 5 * 60_000 + 45_000,
        _ => 35_000,
    }
}
