//! Starting the session of a workflow step without a Mono: the same path the Operator uses for
//! `sessions.start` (store row, settings, first prompt, then the shell installs it), with the app's
//! own defaults where the node sets nothing and the app's projects only. The session is marked as a
//! workflow step's in the store, so it never reaches the sidebar: its run page shows it.
use super::{
    Workflows,
    runner::{CloudInstance, SessionRequest, StartedSession, model_harness},
};
use crate::{monos::CLOUD_ACCOUNT_NEEDS_TOKEN, runtime::locked};
use async_channel::Sender;
use gpui::{App, Context};
use monocode_core::{
    agent::{AccessMode, Settings},
    app_access as app,
    mono::{
        self,
        cloud_api::{self, CloudApi},
        workflows::{
            model::{Checkout, Node, NodeKind, SessionTarget, TargetInstance, Workflow},
            models::{ModelCatalog, account_unavailable, harnesses_used, session_node_problem},
            ordered::OrderedMap,
        },
    },
    provider::Kind,
    store::{Session, native_model},
};
use serde_json::{Value, json};

/// The settings a new workflow session starts from: the app's defaults for the harness (the
/// node's, else the app's default one), read on the UI thread.
pub(crate) struct WorkflowDefaults {
    kind: Kind,
    create: CreateSession,
}
type CreateSession = Box<
    dyn FnOnce(&monocode_core::store::Store, &str) -> Result<(Session, Settings), String> + Send,
>;

impl WorkflowDefaults {
    pub(crate) fn new(
        kind: Kind,
        create: impl FnOnce(&monocode_core::store::Store, &str) -> Result<(Session, Settings), String>
        + Send
        + 'static,
    ) -> Self {
        Self {
            kind,
            create: Box::new(create),
        }
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// Creates the (chat) session row and its starting settings. Call off the UI thread.
    pub(crate) fn create(
        self,
        store: &monocode_core::store::Store,
        cwd: &str,
    ) -> Result<(Session, Settings), String> {
        (self.create)(store, cwd)
    }
}

const REMOTE_TERMINAL: &str = "A terminal step runs on this computer, but this step's project is on another machine. Use a chat step.";

/// A model the caller vouches for, with no settings of its own.
fn bare_model(id: &str) -> monocode_core::catalog::Model {
    monocode_core::catalog::Model {
        id: id.into(),
        name: id.into(),
        alias_target: None,
        efforts: Vec::new(),
        default_effort: None,
        fast: false,
        thinking: false,
        default: false,
        tiers: Vec::new(),
        controls: Vec::new(),
    }
}

/// What the background half of a start made.
struct Made {
    summary: monocode_core::store::Session,
    settings: monocode_core::agent::Settings,
    persisted: String,
}

impl Workflows {
    /// The app project a step names, by full path or folder name (D3: the app's projects only).
    pub(in crate::workflows) fn app_project(&self, named: &str, cx: &App) -> Option<String> {
        self.shell.workflow_project(named, cx)
    }

    /// Starts a workflow node's session. Everything that can be refused is refused before the
    /// session row exists; the answer arrives on `reply`. `draft` only puts the prompt in the
    /// composer (tests).
    pub(in crate::workflows) fn workflow_session(
        &mut self,
        req: SessionRequest,
        draft: bool,
        reply: Sender<Result<StartedSession, String>>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.shell.is_alive() {
            return Err("The app is closing".into());
        }
        // A project on another machine has no local terminal: refused before anything is made,
        // so no empty chat is left behind.
        if req.terminal && monocode_core::surface::is_remote(&req.project) {
            return Err(REMOTE_TERMINAL.into());
        }
        let project = self
            .app_project(&req.project, cx)
            .ok_or("Not one of the app's projects")?;
        // A model alone is started in its own harness, as the picker pins both. A cloud step
        // runs Claude.
        let harness = req
            .harness
            .clone()
            .or_else(|| {
                req.model
                    .as_deref()
                    .and_then(model_harness)
                    .map(str::to_owned)
            })
            .or_else(|| req.target.is_some().then(|| "claude".to_owned()));
        let asked_kind = match &harness {
            Some(id) => Some(Kind::parse(id).ok_or("Unknown harness")?),
            None => None,
        };
        let mut input = json!({
            "project": project,
            "prompt": req.prompt,
            "runtimeMode": req.access,
            "notifyOnComplete": false,
            "draft": draft,
        });
        if let Some(harness) = &harness {
            input["harness"] = json!(harness);
        }
        if let Some(effort) = &req.effort {
            input["effort"] = json!(effort);
        }
        // A cloud session works in its instance's own checkout: never a worktree.
        if req.target.is_none() {
            if req.new_worktree {
                input["workspaceMode"] = json!("worktree");
            }
            if let Some(cwd) = &req.worktree_cwd {
                input["worktreeCwd"] = json!(cwd);
            }
        }
        // The `sessions.start` target, with the instance of another session resolved. The Mono
        // API checks it before a start; this path skips that, so it is checked here, before
        // anything is created.
        let mut cloud = None;
        if let Some(target) = &req.target {
            let instance = match &target.instance {
                CloudInstance::New => json!("new"),
                CloudInstance::OfSession(persisted) => {
                    let local = self
                        .workflow_local_id(persisted)
                        .ok_or("The cloud instance to use is no longer available")?;
                    json!({"session": local})
                }
            };
            let mut options = target.options.clone();
            options.insert("kind".into(), json!(target.kind));
            options.insert("instance".into(), instance);
            input["target"] = Value::Object(options);
            if let Some(account) = &target.account {
                input["account"] = json!(account);
            }
            mono::cloud_api::validate::validate_target(&input["target"], &input)?;
            let parsed = cloud_api::target_from_input(&input)?;
            if let Some(parsed) = &parsed {
                self.shell.refuse_new_session_on(parsed, cx).transpose()?;
            }
            cloud = parsed;
        }
        // The account of a cloud instance: the one the node names, which must carry a token or
        // key (the CLI login of this machine does not travel to a codespace).
        let mut cloud_account = None;
        if let (Some(selector), Some(target)) =
            (input.get("account").and_then(Value::as_str), cloud.as_mut())
        {
            let center = crate::accounts::get(cx).ok_or("Provider accounts are unavailable")?;
            let center = center.read(cx);
            let id = monocode_core::accounts::resolve(&center.book, Kind::Claude, selector)
                .map_err(|error| error.to_string())?;
            if !center.uses_claude_token(&id) {
                return Err(CLOUD_ACCOUNT_NEEDS_TOKEN.into());
            }
            target.account = Some(id.clone());
            cloud_account = Some(center.profile(&id));
        }
        let surface = if req.terminal {
            monocode_core::surface::Surface::Tui
        } else {
            monocode_core::surface::Surface::Chat
        };
        let defaults = self
            .shell
            .workflow_defaults(&project, asked_kind, surface, cx)
            .ok_or("The app is closing")?;
        let kind = defaults.kind();
        // The account a local step runs with: the one it names, resolved like `sessions.start`
        // does (an id or a label of this harness; `default` is the CLI login). A step that names
        // none keeps the account its project has selected for the harness, as the session
        // composer would (`defaults`), which is what the picker and the validator judge it
        // against. It is resolved before a session row exists, so an account that is gone
        // refuses the start. A cloud step takes its account from its target above.
        let local_account = if req.target.is_none() {
            match req.account.as_deref().map(str::trim) {
                None | Some("") => None,
                // The CLI login needs no account support from the harness, as in the catalog.
                Some(selector) if selector == monocode_core::accounts::DEFAULT => {
                    Some(Default::default())
                }
                Some(selector) => {
                    let center =
                        crate::accounts::get(cx).ok_or("Provider accounts are unavailable")?;
                    let center = center.read(cx);
                    let id = monocode_core::accounts::resolve(&center.book, kind, selector)
                        .map_err(|error| match error {
                            monocode_core::accounts::ResolveError::Ambiguous { .. } => {
                                error.to_string()
                            }
                            _ => account_unavailable(selector),
                        })?;
                    Some(center.profile(&id))
                }
            }
        } else {
            None
        };
        // Only Claude's CLI takes a first prompt from the app, so a terminal step that would run
        // anything else is refused before a session exists.
        if req.terminal && kind != Kind::Claude {
            return Err(format!(
                "A terminal step runs Claude only, but this step would run {}. Set the step's harness to claude.",
                kind.label()
            ));
        }
        // The harness the node did not name is the app's default one, and so is a model it did
        // not name. Only what the node says is checked against the catalog.
        let named_account = req
            .account
            .clone()
            .filter(|a| !a.trim().is_empty() && req.target.is_none())
            .or_else(|| req.target.as_ref().and_then(|cloud| cloud.account.clone()));
        let check = (harness.is_some()
            || req.model.is_some()
            || req.effort.is_some()
            || named_account.is_some())
        .then(|| {
            Node::new(
                "start",
                NodeKind::Session {
                    // The project decides which account a step that names none runs with.
                    project: project.clone(),
                    prompt: String::new(),
                    checkout: Checkout::Root,
                    output: OrderedMap::new(),
                    mode: None,
                    surface: None,
                    // An account belongs to a harness: the one the step runs on is judged.
                    harness: harness
                        .clone()
                        .or_else(|| named_account.is_some().then(|| kind.id().to_owned())),
                    model: req.model.clone(),
                    effort: req.effort.clone(),
                    reuse_session: None,
                    nest_under: None,
                    timeout_minutes: None,
                    account: named_account.clone(),
                    access: None,
                    folder: None,
                    link_work_item: None,
                    // Which cloud kind or instance does not matter to the model check; that it is
                    // a cloud step does (Claude runs in the instance, not here).
                    target: req.target.as_ref().map(|cloud| SessionTarget {
                        kind: cloud.kind.clone(),
                        instance: TargetInstance::New,
                        options: OrderedMap::new(),
                    }),
                },
            )
        });
        let probe = self.probes().models;
        let store = self.store.clone();
        let model = req.model.clone();
        let effort = req.effort.clone();
        let request_id = mono::new_id();
        let terminal = req.terminal;
        let access = req.access.clone();
        let work_item = req.work_item.clone();
        let step = req.step.clone();
        let make = {
            let project = project.clone();
            let step = step.clone();
            let input = input.clone();
            let prompt = req.prompt.clone();
            let provider = kind.id().to_owned();
            move || -> Result<Made, String> {
                if let Some(node) = check {
                    let mut probed = Workflow::new("wf-start", "start");
                    probed.nodes.push(node.clone());
                    let catalog = ModelCatalog::for_harnesses(&harnesses_used(&probed), probe);
                    if let Some(problem) = session_node_problem(&node, &catalog) {
                        return Err(problem);
                    }
                }
                let worktree =
                    input.get("workspaceMode").and_then(Value::as_str) == Some("worktree");
                if worktree && monocode_core::git::unborn(std::path::Path::new(&project)) {
                    return Err("This project has no commits yet; make an initial commit before using a new worktree".into());
                }
                let startup = match cloud {
                    Some(target) => {
                        Some(CloudApi::shared(&store)?.begin_start(&project, target, &provider)?)
                    }
                    None => None,
                };
                let note = |e: String| crate::cloud_actions::failure_note(startup.as_ref(), e);
                let mut db = locked(&store).map_err(note)?;
                let (mut summary, mut settings) = match &startup {
                    Some(start) => {
                        let mut settings = monocode_core::agent::Settings::default();
                        if let Some(account) = cloud_account {
                            settings.account = account;
                        }
                        (start.session().clone(), settings)
                    }
                    None => defaults.create(&db, &project).map_err(note)?,
                };
                // A local step runs with its own account, not the project's choice.
                if let Some(account) = local_account {
                    settings.account = account;
                }
                let mut made = None;
                let built = (|| {
                    // The model and effort were judged against the workflow's own catalog above,
                    // which may be unable to list them, so they are applied as given.
                    let native = model
                        .as_deref()
                        .map(|m| native_model(m, &provider).unwrap_or_else(|| m.to_owned()));
                    let mut bare = input.clone();
                    if let Some(fields) = bare.as_object_mut() {
                        fields.remove("effort");
                        if let Some(native) = &native {
                            fields.insert("model".into(), json!(native));
                        }
                    }
                    let known: Vec<_> = native.iter().map(|id| bare_model(id)).collect();
                    settings = app::launch_settings(
                        &bare,
                        &provider,
                        std::mem::take(&mut settings),
                        kind,
                        &known,
                    )?;
                    if let Some(effort) = &effort {
                        settings.effort = Some(effort.clone());
                    }
                    settings.access = AccessMode::from_id(&access);
                    settings.revision = 0;
                    // A cloud session has no local checkout to prepare.
                    if startup.is_none() {
                        app::launch_checkout(&input, &project, summary.id, &mut settings)?;
                    }
                    if worktree {
                        made = settings.worktree_cwd.as_ref().map(std::path::PathBuf::from);
                    }
                    // The item of the event that started the run, linked on this computer only.
                    if let Some(item) = &work_item {
                        db.set_work_item(summary.id, Some(item))?;
                        summary.work_item = Some(item.clone());
                    }
                    summary.title = prompt.chars().take(160).collect();
                    db.title(summary.id, &summary.title)?;
                    if terminal {
                        // The CLI starts in this folder and a terminal has no first send to make a
                        // worktree later: the one the step asked for exists already.
                        settings.new_worktree = false;
                        settings.worktree_base = None;
                    }
                    db.configure_agent(summary.id, &provider, &settings)?;
                    // A terminal takes its prompt on the command line, not from the store.
                    if !terminal {
                        db.prepare_app_prompt(summary.id, &request_id, &prompt)?;
                    }
                    // A terminal session is listed once the CLI has saved a conversation id.
                    summary.has_messages = !terminal;
                    // Marked last, before the shell installs the session: no list ever shows a
                    // step's session, and a start that failed above leaves no mark, so a kept
                    // failed sandbox row stays visible.
                    db.mark_workflow_step_session(&db.persisted_session_id(summary.id)?, &step)?;
                    Ok::<_, String>(())
                })();
                if let Err(e) = built {
                    // Nothing else refers to the row or its worktree yet (a sandbox row is kept:
                    // it is the only handle on the sandbox, see `discard_failed_start`).
                    crate::cloud_actions::discard_failed_start(
                        &mut db,
                        startup.as_ref(),
                        summary.id,
                        &e,
                    );
                    let e = match made.map(|tree| {
                        monocode_core::worktree_management::discard_new(&tree)
                            .map_err(|c| (tree, c))
                    }) {
                        Some(Err((tree, cause))) => format!(
                            "{e} (the new worktree {} was left on disk: {cause})",
                            tree.display()
                        ),
                        _ => e,
                    };
                    return Err(note(e));
                }
                let persisted = db.persisted_session_id(summary.id)?;
                Ok(Made {
                    summary,
                    settings,
                    persisted,
                })
            }
        };
        let work = cx.background_executor().spawn(async move { make() });
        let terminal_prompt = terminal.then(|| req.prompt.clone());
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let started = result
                    .and_then(|made| this.install_started(made, step, draft, terminal_prompt, cx));
                let _ = reply.try_send(started);
            });
        })
        .detach();
        Ok(())
    }

    /// Puts the session a start made into the app and starts watching it.
    fn install_started(
        &mut self,
        made: Made,
        step: monocode_core::store::WorkflowStepMark,
        draft: bool,
        terminal_prompt: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<StartedSession, String> {
        let Made {
            summary,
            settings,
            persisted,
        } = made;
        let local = summary.id;
        if self.shell.is_alive() {
            // The state of a terminal step's turn exists before its pane can report anything.
            if terminal_prompt.is_some() {
                self.live.tui.insert(local, Default::default());
            }
            // Marked before it is installed, so no list ever draws it.
            let _ = self
                .shell
                .workflow_step_started(local, &persisted, step, cx);
            let opened = match &terminal_prompt {
                Some(prompt) => self
                    .shell
                    .workflow_install_tui(summary, &settings, prompt, cx)
                    .unwrap_or(false),
                None => {
                    let _ = self.shell.mono_install_app(summary, settings, draft, cx);
                    true
                }
            };
            if !opened {
                self.live.tui.remove(&local);
                return Err("The terminal session could not be opened.".into());
            }
        }
        self.live.ids.insert(persisted.clone(), local);
        // A terminal turn is told by the pane's events, which wake the wait as they come; the CLI
        // takes a while to show a turn, which is not a reason to give up.
        if terminal_prompt.is_some() {
            let settled = self.workflow_settled(local, true, cx);
            return Ok(StartedSession {
                session_id: persisted,
                settled,
            });
        }
        let view = self.shell.mono_session_entity(local, cx);
        let armed = match &view {
            Some(view) => {
                self.workflow_watch(local, view, cx);
                // A draft only leaves the prompt in the composer: no turn is coming for the run
                // to wait on, so it is not armed (it gives up after a while, as for any prompt
                // that is never taken).
                !draft && view.read(cx).workflow_working()
            }
            None => false,
        };
        let settled = self.workflow_settled(local, armed, cx);
        Ok(StartedSession {
            session_id: persisted,
            settled,
        })
    }
}
