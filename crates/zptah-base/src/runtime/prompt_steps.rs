//! The steps a prompt goes through after a Mono's head (intro, brief, clock) is in place: text
//! attachments, `/skill` and `@file` expansion, `@note:` bodies, the orchestrator and Operator
//! preambles, the terminals and Today task preambles, and the visual introduction. A turn that
//! is retried in a fresh session (spec 6.2) runs them again on the prompt it rebuilds, so the
//! retry carries everything the first attempt did.
use super::{
    Database, locked, shlex_quote, terminals_read_preamble, today_task_preamble, visual_discovery,
};
use monocode_core::{
    agent::Settings,
    provider::{self, Kind},
    store::Session,
};
use std::path::Path;

pub(super) struct PromptSteps<'a> {
    pub kind: Kind,
    pub store: &'a Database,
    pub summary: &'a Session,
    pub settings: &'a Settings,
    pub raw_native_command: bool,
}

impl PromptSteps<'_> {
    /// `prompt` as `provider_id` receives it (`None`: a fresh session), with the visual
    /// introduction when the visual bridge runs (`visual` is the app executable) and that
    /// provider session has not had it yet. The introduction is returned so the caller can
    /// remember it once the turn succeeds.
    pub(super) fn apply(
        &self,
        prompt: &str,
        provider_id: Option<&str>,
        visual: Option<&Path>,
    ) -> Result<(String, Option<visual_discovery::Discovery>), String> {
        let kind = self.kind;
        let cwd = self
            .settings
            .worktree_cwd
            .as_deref()
            .unwrap_or(&self.summary.cwd);
        let mut prompt = provider::prepare_prompt(
            kind,
            prompt,
            cwd,
            &self.settings.attachments,
            &self.settings.account,
        )?;
        if !self.raw_native_command && prompt.contains("@note:") {
            let notes = locked(self.store)?.notes()?;
            for note in notes {
                let token = format!("@note:{}", note.id);
                if prompt
                    .lines()
                    .filter(|line| !line.trim_start().starts_with('>'))
                    .flat_map(str::split_whitespace)
                    .any(|word| word.trim_end_matches([',', '.', ';']) == token)
                {
                    prompt = format!(
                        "Referenced note: {}\n<note>\n{}\n</note>\n\n{prompt}",
                        note.title,
                        monocode_core::response::limit(&note.body, 64_000)
                    );
                }
            }
        }
        if !self.raw_native_command && self.settings.orchestrator {
            prompt = format!(
                "{}\n\nUser request:\n{prompt}",
                monocode_core::orchestration::INSTRUCTIONS
            );
        }
        if !self.raw_native_command && self.settings.operator_enabled {
            let cli = std::env::current_exe().map_err(|e| e.to_string())?;
            prompt = format!(
                "You have zptah app access for this project. Use the CLI: {} app ACTION --json JSON. Supported actions: models.list {{}}, sessions.list {{}}, sessions.read {{sessionId}}, sessions.start {{prompt,harness?,model?,title?,draft?,reveal?,target?}} (target {{kind:\"codespace\"|\"sandbox\",instance?:\"new\"|\"<name>\"|{{session:<sessionId>}},...options}} runs a Claude session in a cloud instance of this project: a GitHub codespace or a Docker Sandbox; check both with cloud.status; instance defaults to \"new\"; options apply only to a new instance: codespace takes branch? and machine?, sandbox takes branch?, cpus?, memory? and ttl?; a name or {{session:<sessionId>}} reuses an existing instance: an existing sandbox returns a ready session at once (the project must already have a session on it) and the first send wakes it if it is stopped, while an existing codespace returns a pending start like a new one; creating or connecting can take minutes: on a timeout repeat the same call with --request-id <the requestId in the reply>), sessions.list/read also return target ({{kind:\"local\"}} or {{kind,instance,state}}) and, for cloud sessions, cloudState, sessions.send/draft {{sessionId,prompt}} (a send to a session on a stopped instance wakes it and asks you to retry in a minute with a new request ID), sessions.stop {{sessionId}}, sessions.pullEvidence {{sessionId,path?,taskId?}} (copies a cloud session's files from its codespace or sandbox .evidence/ folder to this machine and returns their paths; taskId also appends them as file:// URLs to that Today task's note), folders.list {{}}, folders.move {{sessionId,folderId?,newFolderName?}}, notes.list {{}}, notes.read {{id}}, notes.write {{id?,title,body}}, worktrees.list {{}}, cloud.list {{kind?}}, cloud.status {{kind?}} (without kind they cover the backends this project uses or has set up, and say how to enable one when there are none), cloud.create {{kind:\"codespace\",branch?,machine?,displayName?}}, cloud.stop {{sessionId | kind+instance}}, cloud.resume {{sessionId | kind+instance}}, terminals.list {{}} and terminals.read {{id,lines?}} (read-only: the terminals open in this project or your worktree, secrets masked; only a Mono opens or drives terminals). Scope is this thread's project. App credentials are in the environment; never print them. Respect the user’s request and selected access policy.\n\n{prompt}",
                shlex_quote(&cli.to_string_lossy())
            );
        }
        // A plain local session (no Operator, no Mono) can still read the project's terminals.
        if !self.raw_native_command
            && !self.settings.operator_enabled
            && self.settings.mono.is_none()
            && !self.summary.cwd.starts_with("remote://")
        {
            let cli = std::env::current_exe().map_err(|e| e.to_string())?;
            prompt = format!(
                "{}\n\n{prompt}",
                terminals_read_preamble(&shlex_quote(&cli.to_string_lossy()))
            );
        }
        if !self.raw_native_command
            && self.settings.mono.is_none()
            && let Some(task) = {
                let guard = locked(self.store)?;
                // A failed lookup only skips the preamble; it must not fail the turn.
                guard
                    .today_session_task(self.summary.id)
                    .and_then(|linked| linked.map(|id| guard.today_task(&id)).transpose())
                    .unwrap_or_else(|problem| {
                        eprintln!("Could not look up the linked Today task: {problem}");
                        None
                    })
                    .flatten()
            }
        {
            let cli = std::env::current_exe().map_err(|e| e.to_string())?;
            prompt = format!(
                "{}\n\n{prompt}",
                today_task_preamble(&task.key, &task.title, &shlex_quote(&cli.to_string_lossy()))
            );
        }
        let mut introduction = None;
        if let Some(executable) = visual {
            introduction = visual_discovery::Discovery::prepare(
                &*locked(self.store)?,
                self.summary.id,
                kind,
                &self.settings.account.id,
                provider_id,
                executable,
            )?;
            if let Some(discovery) = &introduction {
                prompt = discovery.prepend(prompt);
            }
        }
        Ok((prompt, introduction))
    }
}
