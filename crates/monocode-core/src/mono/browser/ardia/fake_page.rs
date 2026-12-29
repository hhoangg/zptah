//! The page the fake `ardia` shows to the act tools: elements with refs and attributes, forms,
//! and the replies of `snapshot -i`, `get attr`, `form`, `get title` and the act commands, built
//! from the recorded replies in `fixtures/` (shapes are kept exact; the values are the test's).
//!
//! Measured on a real Ardia (2026-11-28) and kept here: `snapshot` never marks the focus (the gate
//! asks with one fixed `eval`); `get count form` and `get attr "form >> nth=i" action` read the
//! forms; an absent attribute is `{"attribute":..,"value":null}` with exit 0; `check` on a button
//! clicks it and only then fails; `press @eN KEY` presses in that element; with no form `form`
//! answers `count: 0` and no `submits`; with an open dialog `snapshot -i` is scoped to it and says
//! so in `modal`, and the full `snapshot` shows its text.
//!
//! Also measured and kept: `eval` is always sent with `--isolated`; `press @eN Enter` and
//! `Control+Enter` answer `{pressed, in, changes}`; with a dialog open the full snapshot nests
//! its text under the `- dialog` line; a `target=_blank` click opens a target no tab lists.
//!
//! Not measured against a real Ardia (marked where used): the reply of `hover` on success (the
//! key that names the act is a guess: the gate does not read it).
//!
//! The pointer replies are the ones measured on Ardia 0.7.0 (2026-12-02): `moved`, `down` and `up`
//! acknowledgements, the `dblclick` reply, and for a native HTML5 drag (a `draggable` element)
//! `input_not_delivered` for the moves, the release and `Escape`, with the trusted drag events a
//! recorder would have seen (a move to a new element gives `dragenter`, a second move to the same
//! point gives `dragover`, `:hover` stays on `html:1`).
use super::runner::{Output, RunFailure};
use super::tests::{json_of, State};
use serde_json::{json, Value};
use std::collections::HashMap;

const CLICK_ADD: &str = include_str!("fixtures/act_click_add.json");
const CLICK_LINK: &str = include_str!("fixtures/act_click_link.json");
const TYPE: &str = include_str!("fixtures/act_type.json");
const FILL_PASSWORD: &str = include_str!("fixtures/act_fill_password.json");
const PRESS_TAB: &str = include_str!("fixtures/act_press_tab.json");
const PRESS_ENTER: &str = include_str!("fixtures/act_press_enter.json");
const SELECT: &str = include_str!("fixtures/act_select.json");
const UPLOAD: &str = include_str!("fixtures/act_upload.json");
const STALE: &str = include_str!("fixtures/browse_stale_ref.json");
const UNKNOWN_REF: &str = include_str!("fixtures/act_unknown_ref.json");
const SUPERSEDED: &str = include_str!("fixtures/act_vocab_superseded.json");
const SUPERSEDED_NAVIGATED: &str = include_str!("fixtures/act_vocab_superseded_navigated.json");
const NOT_VISIBLE: &str = include_str!("fixtures/act_not_visible.json");
const SNAPSHOT_I: &str = include_str!("fixtures/browse_snapshot_interactive.json");
const GET_TITLE: &str = include_str!("fixtures/browse_get_title.json");
const GET_ATTR: &str = include_str!("fixtures/get_attr_type.json");
const FORM: &str = include_str!("fixtures/browse_form_login.json");
const CDP_CLOSE: &str = include_str!("fixtures/cdp_close_target.json");
const PRESS_IN_ENTER: &str = include_str!("fixtures/act_press_in_enter.json");
const PRESS_IN_CTRL_ENTER: &str = include_str!("fixtures/act_press_in_ctrl_enter.json");
const DAEMON_GONE: &str = include_str!("fixtures/browse_daemon_unreachable.json");

/// One element of the fake page.
#[derive(Clone, Debug, Default)]
pub(super) struct El {
    pub r: String,
    pub role: String,
    pub name: String,
    /// `type`, `autocomplete`, `href`, `formaction`, `name` ... as `get attr` reads them.
    pub attrs: HashMap<String, String>,
    /// What a `fill` or `type` put in the field: a snapshot shows it, as a real page's text or
    /// one-time code field (or a password field shown as text) does.
    pub value: String,
}
impl El {
    pub fn new(r: &str, role: &str, name: &str) -> Self {
        Self {
            r: r.into(),
            role: role.into(),
            name: name.into(),
            attrs: HashMap::new(),
            value: String::new(),
        }
    }
    pub fn attr(mut self, key: &str, value: &str) -> Self {
        self.attrs.insert(key.into(), value.into());
        self
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Page {
    pub title: String,
    pub elements: Vec<El>,
    /// The `action` attribute of each form, in order (`None`: a form with no action).
    pub forms: Vec<Option<String>>,
    /// The reply of the `form` command (`None`: the page has no form: `count: 0`).
    pub form: Option<Value>,
    /// The `form` command is refused.
    pub form_refuses: bool,
    /// What the focus `eval` answers as an object (`None`: `{"tag":"BODY"}`).
    pub focus: Option<Value>,
    pub epoch: u64,
    /// The text the full `snapshot` (no `-i`) shows.
    pub full: Option<String>,
    /// The `modal` of `snapshot -i` (a dialog is open).
    pub modal: Option<Value>,
}

/// The focus `eval` result of a plain text input.
pub(super) fn focus_input(input_type: &str, name: Option<&str>, label: Option<&str>) -> Value {
    json!({"tag": "INPUT", "type": input_type, "ac": null, "name": name, "label": label, "text": null, "ce": false, "sh": false, "fi": null, "sb": null, "fa": null, "hr": null})
}

/// The focus `eval` result of a button (`form`: its index among the forms).
pub(super) fn focus_button(text: &str, form: Option<usize>) -> Value {
    json!({"tag": "BUTTON", "type": "submit", "ac": null, "name": null, "label": null, "text": text, "ce": false, "sh": false, "fi": form, "sb": text, "fa": null, "hr": null})
}

/// How a command that is made to fail fails.
#[derive(Clone, Copy, Debug)]
pub(super) enum FailKind {
    /// Ardia went away while the command ran (exit 2).
    Gone,
    Timeout,
    /// Exit 0 with a reply nobody can read.
    Garbage,
}

fn ok(value: Value) -> Result<Output, RunFailure> {
    Ok(Output {
        code: 0,
        stdout: value.to_string(),
        stderr: String::new(),
    })
}
fn refused(text: &str) -> Result<Output, RunFailure> {
    Ok(Output {
        code: 1,
        stdout: text.into(),
        stderr: String::new(),
    })
}
fn with_data(fixture: &str, edit: impl FnOnce(&mut Value)) -> Result<Output, RunFailure> {
    let mut reply = json_of(fixture);
    edit(&mut reply["data"]);
    ok(reply)
}

impl State {
    /// The session selects another tab: the page of the popup is put away.
    pub(super) fn leave_popup(&mut self) {
        let Some(popup) = self.bound_popup.take() else {
            return;
        };
        if let Some(entry) = self.popups.iter_mut().find(|(id, _)| *id == popup) {
            entry.1 = self.url.clone();
        }
        if let Some((url, page)) = self.parked.take() {
            self.url = url;
            self.page = page;
        }
    }

    /// `tab <targetId>`: Ardia finds a popup by its target id and names no app tab for it.
    pub(super) fn bind_popup(&mut self, id: &str) -> Option<Result<Output, RunFailure>> {
        let known = self.popup_openers.contains_key(id) || id.starts_with("POPUP");
        let Some((_, url)) = self.popups.iter().find(|(t, _)| t == id).cloned() else {
            return known.then(|| {
                refused(
                    r#"{"success":false,"data":null,"error":"Tab not found","code":"tab_not_found"}"#,
                )
            });
        };
        let page = self.pages.get(&url).cloned().unwrap_or_default();
        self.parked = Some((
            std::mem::replace(&mut self.url, url.clone()),
            std::mem::replace(&mut self.page, page),
        ));
        self.bound_popup = Some(id.to_owned());
        let app_tab = self.popup_app_tabs.get(id);
        Some(ok(
            json!({"success": true, "data": {"tabId": "t7", "appTabId": app_tab, "targetId": id, "title": "Popup", "url": url}, "error": null}),
        ))
    }

    /// The reply to a `browse` command that deals with the fake page, or `None` for a command
    /// this module does not know.
    pub(super) fn page_reply(
        &mut self,
        cmd: &[&str],
        values: &[&str],
    ) -> Option<Result<Output, RunFailure>> {
        if self
            .on_cmd
            .as_ref()
            .is_some_and(|(name, _)| cmd.first() == Some(&name.as_str()))
        {
            if let Some((_, hook)) = self.on_cmd.take() {
                hook(self);
            }
        }
        if let Some((name, kind)) = self.fail_on.clone() {
            if cmd.first() == Some(&name.as_str()) {
                self.fail_on = None;
                self.act_sent
                    .push(cmd.iter().chain(values).map(|s| s.to_string()).collect());
                return Some(match kind {
                    FailKind::Gone => {
                        self.up = false;
                        Ok(Output {
                            code: 2,
                            stdout: DAEMON_GONE.into(),
                            stderr: String::new(),
                        })
                    }
                    FailKind::Timeout => Err(RunFailure::TimedOut),
                    FailKind::Garbage => Ok(Output {
                        code: 0,
                        stdout: "not json at all".into(),
                        stderr: String::new(),
                    }),
                });
            }
        }
        match (cmd, values) {
            (["get", "title"], []) => Some(with_data(GET_TITLE, |d| {
                d["title"] = json!(self.page.title.clone());
            })),
            (["snapshot", ..], []) if !self.page.elements.is_empty() => {
                let interactive = cmd.contains(&"-i");
                let refs: serde_json::Map<String, Value> = self
                    .page
                    .elements
                    .iter()
                    .map(|e| (e.r.clone(), json!({"name": e.name, "role": e.role})))
                    .collect();
                let lines: Vec<String> = self
                    .page
                    .elements
                    .iter()
                    .map(|e| match e.value.as_str() {
                        "" => format!("- {} \"{}\" [ref={}]", e.role, e.name, e.r),
                        value => format!("- {} \"{}\" [ref={}]: {value}", e.role, e.name, e.r),
                    })
                    .collect();
                let origin = self
                    .snapshot_origin
                    .clone()
                    .unwrap_or_else(|| self.url.clone());
                let epoch = self.page.epoch;
                let (full, modal) = (self.page.full.clone(), self.page.modal.clone());
                Some(with_data(SNAPSHOT_I, move |d| {
                    d["origin"] = json!(origin);
                    d["refs"] = Value::Object(refs);
                    d["snapshot"] = json!(lines.join("\n"));
                    d["epoch"] = json!(epoch);
                    match (interactive, full, modal) {
                        // The full snapshot shows the text of a dialog.
                        (false, Some(full), _) => d["snapshot"] = json!(full),
                        (true, _, Some(modal)) => d["modal"] = modal,
                        _ => {}
                    }
                }))
            }
            (["eval"], _) => panic!("an eval without --isolated: the page's own world can lie"),
            (["eval", "--isolated"], [script]) if *script == super::upstream::GMAIL_SCRIPT => {
                let mut mail = self.gmail.clone().unwrap_or(json!({"open": false}));
                mail["url"] = json!(self.url);
                Some(ok(
                    json!({"success": true, "data": {"origin": self.url, "result": mail.to_string()}, "error": null}),
                ))
            }
            (["eval", "--isolated"], [script]) if *script != super::upstream::FOCUS_SCRIPT => {
                assert!(
                    super::pointer::scripts::is_pointer_gate_script(script),
                    "the only evals the gate sends are its own fixed scripts (the focus script and the pointer set)"
                );
                Some(self.pointer_eval(script))
            }
            (["mouse", sub, rest @ ..], values) => Some(self.mouse(sub, rest, values)),
            (["get", "box"], [target]) => Some(self.get_box(target)),
            (["eval", "--isolated"], [script]) => {
                self.evals.push(script.to_string());
                assert_eq!(
                    *script,
                    super::upstream::FOCUS_SCRIPT,
                    "the only eval the gate sends is its own fixed focus script"
                );
                if self.focus_fails {
                    return Some(refused(
                        r#"{"success":false,"data":null,"error":"eval is unavailable","code":"command_failed"}"#,
                    ));
                }
                let forms = self.page.forms.len();
                let result = self.focus_raw.clone().unwrap_or_else(|| {
                    let mut focus = self
                        .page
                        .focus
                        .clone()
                        .unwrap_or_else(|| json!({"tag": "BODY"}));
                    // The script also reports `document.forms.length`.
                    if focus.get("fl").is_none() {
                        focus["fl"] = json!(forms);
                    }
                    focus.to_string()
                });
                Some(ok(
                    json!({"success": true, "data": {"origin": "file://", "result": result}, "error": null}),
                ))
            }
            (["cdp", "--target", "browser"], ["Target.getTargets"]) => {
                if self.targets_fail {
                    return Some(refused(
                        r#"{"success":false,"data":null,"error":"cdp is unavailable","code":"command_failed"}"#,
                    ));
                }
                self.late_popups
                    .iter_mut()
                    .for_each(|p| p.0 = p.0.saturating_sub(1));
                let (due, later) = std::mem::take(&mut self.late_popups)
                    .into_iter()
                    .partition(|p| p.0 == 0);
                self.late_popups = later;
                let due: Vec<(usize, String, String)> = due;
                self.popups
                    .extend(due.into_iter().map(|(_, id, url)| (id, url)));
                let own_url = self.parked.as_ref().map_or(&self.url, |(url, _)| url);
                // The shape measured on Ardia 0.7.0: `data.result.targetInfos[]`.
                let mut infos = vec![
                    json!({"targetId": super::tests::BOUND_TARGET, "type": "page", "title": "Page", "url": own_url, "attached": true}),
                    json!({"targetId": "BACKGROUNDPAGE0001", "type": "background_page", "title": "Extension", "url": "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/bg.html", "attached": false}),
                ];
                if let Some((_, url, title)) = &self.user_tab {
                    infos.push(json!({"targetId": super::tests::USER_TARGET, "type": "page", "title": title, "url": url, "attached": false}));
                }
                for (target, url) in &self.popups {
                    let opener = self
                        .popup_openers
                        .get(target)
                        .map_or(super::tests::BOUND_TARGET, String::as_str);
                    let url = if self.bound_popup.as_ref() == Some(target) {
                        &self.url
                    } else {
                        url
                    };
                    let mut info = json!({"targetId": target, "type": "page", "title": "Popup", "url": url, "attached": false, "openerId": opener, "canAccessOpener": true});
                    if opener.is_empty() {
                        info.as_object_mut().unwrap().remove("openerId");
                    }
                    infos.push(info);
                }
                for _ in 0..self.nameless_popups {
                    infos.push(json!({"type": "page", "title": "Popup", "url": "https://nameless.example/"}));
                }
                for (target, _, url) in &self.new_tabs {
                    infos.push(json!({"targetId": target, "type": "page", "title": "Tab", "url": url, "attached": false, "openerId": super::tests::BOUND_TARGET}));
                }
                Some(ok(
                    json!({"success": true, "data": {"method": "Target.getTargets", "target": "browser", "session": "attached", "result": {"targetInfos": infos}}, "error": null}),
                ))
            }
            (["cdp"], ["Page.getNavigationHistory"]) => {
                // Measured on Ardia: `data.result.{currentIndex, entries[]}` of the attached tab.
                let Some((at, entries)) = self.nav_history.clone() else {
                    return Some(refused(
                        r#"{"success":false,"data":null,"error":"cdp is unavailable","code":"command_failed"}"#,
                    ));
                };
                let entries: Vec<Value> = entries
                    .iter()
                    .enumerate()
                    .map(|(i, (url, transition))| json!({"id": 40 + i, "url": url, "userTypedURL": url, "title": "", "transitionType": transition}))
                    .collect();
                Some(ok(
                    json!({"success": true, "data": {"method": "Page.getNavigationHistory", "target": "t6", "session": "attached", "result": {"currentIndex": at, "entries": entries}}, "error": null}),
                ))
            }
            (["cdp", "--param", param, "--target", "browser"], ["Target.closeTarget"]) => {
                let target = param.strip_prefix("targetId=").unwrap_or("").to_owned();
                self.target_closes.push(target.clone());
                if self.close_target_fails {
                    return Some(refused(
                        r#"{"success":false,"data":null,"error":"No target with that id","code":"command_failed"}"#,
                    ));
                }
                self.popups.retain(|(id, _)| *id != target);
                Some(ok(json_of(CDP_CLOSE)))
            }
            (["flow", rest @ ..], _) => self.flow_reply(rest, values),
            (["get", "count"], ["form"]) => Some(ok(
                json!({"success": true, "data": {"count": self.page.forms.len(), "selector": "form"}, "error": null}),
            )),
            (["get", "attr"], [target, name]) => Some(self.get_attr(target, name)),
            (["form"], []) => Some(if self.page.form_refuses {
                refused(
                    r#"{"success":false,"data":null,"error":"No form on the page","code":"command_failed"}"#,
                )
            } else {
                match &self.page.form {
                    Some(form) => with_data(FORM, |d| *d = form.clone()),
                    // No form: a count of 0 and no `submits` key (measured).
                    None => ok(
                        json!({"success": true, "data": {"url": self.url, "count": 0, "more": false, "stopped": null, "fields": []}, "error": null}),
                    ),
                }
            }),
            (
                ["click" | "check" | "uncheck" | "hover" | "fill" | "type" | "select" | "upload"],
                [target, ..],
            ) => {
                self.act_sent
                    .push(cmd.iter().chain(values).map(|s| s.to_string()).collect());
                if matches!(cmd[0], "fill" | "type") {
                    let r = target.trim_start_matches('@');
                    if let (Some(el), Some(text)) = (
                        self.page.elements.iter_mut().find(|e| e.r == r),
                        values.get(1),
                    ) {
                        el.value = text.to_string();
                    }
                }
                Some(self.act(cmd[0], target, &values[1..]))
            }
            (["press"], [key]) => {
                self.act_sent.push(vec!["press".into(), key.to_string()]);
                if *key == "Escape" && self.pt.drag_active {
                    return Some(self.pt.escape_in_drag());
                }
                Some(self.press(key, None))
            }
            (["press"], [target, key]) => {
                self.act_sent
                    .push(vec!["press".into(), target.to_string(), key.to_string()]);
                if let Err(reply) = self.element(target) {
                    return Some(reply);
                }
                Some(self.press(key, Some(target)))
            }
            _ => None,
        }
    }

    fn element(&self, target: &str) -> Result<El, Result<Output, RunFailure>> {
        let r = target.trim_start_matches('@');
        if let Some(code) = self.broken.get(r) {
            return Err(match *code {
                "vocab_superseded" => ok(json_of(SUPERSEDED)),
                "vocab_superseded_navigated" => ok(json_of(SUPERSEDED_NAVIGATED)),
                "not_visible" => ok(json_of(NOT_VISIBLE)),
                "unknown_ref" => ok(json_of(UNKNOWN_REF)),
                _ => ok(json_of(STALE)),
            }
            .map(|mut o| {
                o.code = 1;
                o
            }));
        }
        self.page
            .elements
            .iter()
            .find(|e| e.r == r)
            .cloned()
            .ok_or_else(|| {
                ok(json_of(STALE)).map(|mut o| {
                    o.code = 1;
                    o
                })
            })
    }

    fn get_attr(&mut self, target: &str, name: &str) -> Result<Output, RunFailure> {
        if self.attr_fail.iter().any(|a| a == name) {
            return refused(
                r#"{"success":false,"data":null,"error":"The attribute could not be read","code":"command_failed"}"#,
            );
        }
        let value = if target == "form" {
            self.page.forms.first().cloned()
        } else if let Some(n) = target
            .strip_prefix("form >> nth=")
            .and_then(|n| n.parse::<usize>().ok())
        {
            // Measured: `form:nth-of-type(N)` does not find the Nth form; `form >> nth=N` does.
            self.page.forms.get(n).cloned()
        } else {
            match self.element(target) {
                // An absent attribute is a reply with `value: null`, not a refusal (measured).
                Ok(el) => Some(el.attrs.get(name).cloned()),
                Err(reply) => return reply,
            }
        };
        match value {
            Some(v) => with_data(GET_ATTR, |d| {
                d["attribute"] = json!(name);
                d["value"] = json!(v);
            }),
            None => refused(
                r#"{"success":false,"data":null,"error":"No element matches the selector","code":"command_failed"}"#,
            ),
        }
    }

    fn act(&mut self, cmd: &str, target: &str, rest: &[&str]) -> Result<Output, RunFailure> {
        let el = match self.element(target) {
            Ok(el) => el,
            Err(reply) => return reply,
        };
        if let Some(text) = self.act_error.take() {
            return refused(
                &json!({"success": false, "data": null, "error": text, "code": "command_failed"})
                    .to_string(),
            );
        }
        let url = self.url.clone();
        // The last step of a login in a popup: it tells its opener (which moves on) and closes.
        if let (true, Some(to)) = (cmd == "click", el.attrs.get("logs_in_opener")) {
            let popup = self.bound_popup.clone();
            self.popups.retain(|(id, _)| Some(id) != popup.as_ref());
            let page = self.pages.get(to).cloned().unwrap_or_default();
            self.parked = Some((to.clone(), page));
            if el.attrs.contains_key("reply_is_lost") {
                return refused(
                    r#"{"success":false,"data":null,"error":"That tab was closed","code":"tab_gone"}"#,
                );
            }
        }
        match cmd {
            "click"
                if !el.attrs.contains_key("target")
                    && (el.attrs.contains_key("navigates_to")
                        || (el.role == "link"
                            && el.attrs.get("href").is_some_and(|h| h.starts_with("http")))) =>
            {
                let to = el
                    .attrs
                    .get("navigates_to")
                    .or_else(|| el.attrs.get("href"))
                    .cloned()
                    .unwrap();
                self.url = to.clone();
                if let Some(next) = self.pages.get(&to) {
                    self.page = next.clone();
                } else {
                    self.page.epoch += 1;
                    self.page.elements.clear();
                }
                with_data(CLICK_LINK, |d| {
                    d["clicked"] = json!(target);
                    d["changes"]["url"] = json!({"from": url, "to": to});
                    if let Some(network) = el.attrs.get("network") {
                        d["changes"]["network"] = serde_json::from_str(network).unwrap();
                    }
                })
            }
            "click" => {
                // Measured: a `target=_blank` link (or `window.open`) opens a page target that
                // `tab list` shows with no `appTabId`, `changes` says nothing, and the user's
                // window switches to the Mono's profile.
                if el.attrs.contains_key("target") {
                    self.popup_clicks += 1;
                }
                if el.attrs.contains_key("target") || el.attrs.contains_key("opens_popup") {
                    let url = el
                        .attrs
                        .get("href")
                        .or_else(|| el.attrs.get("opens_popup"))
                        .cloned()
                        .unwrap_or_default();
                    let n = self.popups.len() + self.target_closes.len() + 1;
                    let id = format!("POPUP{n:04}");
                    let opener = match (&self.bound_popup, el.attrs.contains_key("noopener")) {
                        (_, true) => Some(String::new()),
                        (Some(popup), _) => Some(popup.clone()),
                        _ if self.bound_user => Some(super::tests::USER_TARGET.to_owned()),
                        _ => None,
                    };
                    if let Some(opener) = opener {
                        self.popup_openers.insert(id.clone(), opener);
                    }
                    self.popups.push((id, url));
                    self.window_profile = super::tests::PROFILE.to_owned();
                }
                with_data(CLICK_ADD, |d| {
                    d["clicked"] = json!(target);
                    // The recorded click inserted a button `e12`; only an element that does so here.
                    if !el.attrs.contains_key("adds") {
                        d["changes"]["added"] = json!([]);
                    }
                    // `network`: the requests the click caused, as a JSON list.
                    if let Some(network) = el.attrs.get("network") {
                        d["changes"]["network"] = serde_json::from_str(network).unwrap();
                    }
                })
            }
            "fill"
                if el.attrs.get("type").map(String::as_str) == Some("password")
                    || el.attrs.contains_key("hidden_password") =>
            {
                with_data(FILL_PASSWORD, |d| d["filled"] = json!(target))
            }
            "fill" => with_data(TYPE, |d| {
                let changes = d["changes"].clone();
                *d = json!({"filled": target, "changes": changes});
            }),
            "type" => with_data(TYPE, |d| d["typed"] = json!(target)),
            // Measured: `check` on a button CLICKS it (the page script ran) and only then fails.
            "check" | "uncheck"
                if !matches!(
                    el.role.as_str(),
                    "checkbox" | "radio" | "switch" | "menuitemcheckbox" | "menuitemradio"
                ) =>
            {
                self.misclicks += 1;
                refused(&format!(
                    r#"{{"success":false,"data":null,"error":"Clicking {target} didn't check it","code":"command_failed"}}"#
                ))
            }
            "select" => with_data(SELECT, |d| d["selected"] = json!(rest)),
            "upload" => with_data(UPLOAD, |d| d["uploaded"] = json!(rest)),
            // Not measured: the key that names a successful check, uncheck or hover.
            other => with_data(PRESS_TAB, |d| {
                let changes = d["changes"].clone();
                *d = json!({ (match other { "check" => "checked", "uncheck" => "unchecked", _ => "hovered" }): target, "changes": changes });
            }),
        }
    }

    fn press(&mut self, key: &str, target: Option<&str>) -> Result<Output, RunFailure> {
        let enter = key
            .rsplit('+')
            .next()
            .is_some_and(|k| matches!(k, "Enter" | "NumpadEnter" | "Return"));
        if enter {
            if let Some(to) = self.enter_to.clone() {
                let from = self.url.clone();
                self.url = to.clone();
                return with_data(PRESS_ENTER, |d| {
                    d["pressed"] = json!(key);
                    if let Some(target) = target {
                        d["in"] = json!(target);
                    }
                    d["changes"]["url"] = json!({"from": from, "to": to});
                    d["changes"]["network"][0]["url"] = json!("https://shop.example/session");
                    if !self.posts.is_empty() {
                        d["changes"]["network"] = Value::Array(
                            self.posts
                                .iter()
                                .map(|u| json!({"method": "POST", "url": u, "type": "Document", "statuses": [], "status": 200, "failed": null}))
                                .collect(),
                        );
                    }
                });
            }
        }
        match (target, key) {
            // Measured: a key pressed in an element reports where it landed.
            (Some(target), "Enter") => with_data(PRESS_IN_ENTER, |d| d["in"] = json!(target)),
            (Some(target), "Control+Enter") => {
                with_data(PRESS_IN_CTRL_ENTER, |d| d["in"] = json!(target))
            }
            _ => with_data(PRESS_TAB, |d| {
                d["pressed"] = json!(key);
                if let Some(target) = target {
                    d["in"] = json!(target);
                }
            }),
        }
    }
}

// ---- the pointer tools (`browser_mouse`, `browser_drag`, g refs) ----

/// How the fake `mouse` command reads its numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Convention {
    /// CSS pixels of the viewport.
    Css,
    /// Device pixels: CSS times this factor.
    Device(f64),
    /// Window coordinates: CSS plus this offset (set `PointFake::outer` to match).
    Offset(f64, f64),
}

impl Convention {
    fn to_css(self, x: f64, y: f64) -> (f64, f64) {
        match self {
            Self::Css => (x, y),
            Self::Device(k) => (x / k, y / k),
            Self::Offset(ox, oy) => (x - ox, y - oy),
        }
    }
}

/// One element of the pointer page: a box, a stacking order, a parent and what the point script
/// reports about it.
#[derive(Clone, Debug)]
pub(super) struct PEl {
    pub path: String,
    pub parent: Option<String>,
    pub tag: String,
    pub role: Option<String>,
    pub label: Option<String>,
    pub text: Option<String>,
    /// `[x, y, w, h]` in CSS px.
    pub rect: [f64; 4],
    pub z: i32,
    /// The element is what the page script calls interactive (button, link, role, onclick...).
    pub interactive: bool,
    pub frame: bool,
    pub shadow: bool,
    pub canvas: bool,
    pub transform: bool,
    /// `type`, `ac`, `name`, `href`, `target`, `fa`, `sb`, `cursor`.
    pub attrs: HashMap<String, String>,
    pub form: Option<usize>,
    pub disabled: bool,
    /// `contenteditable` (what `isContentEditable` answers).
    pub editable: bool,
    /// The element is, holds or sits beside a `type=file` input.
    pub file_zone: bool,
    /// A plain leaf the calibration may use.
    pub probe: bool,
    /// The element has `draggable=true`: a press and a move on it start a native HTML5 drag.
    pub draggable: bool,
}

impl PEl {
    pub fn new(path: &str, tag: &str, rect: [f64; 4]) -> Self {
        Self {
            path: path.into(),
            parent: None,
            tag: tag.into(),
            role: None,
            label: None,
            text: None,
            rect,
            z: 1,
            interactive: false,
            frame: false,
            shadow: false,
            canvas: false,
            transform: false,
            attrs: HashMap::new(),
            form: None,
            disabled: false,
            editable: false,
            file_zone: false,
            probe: false,
            draggable: false,
        }
    }
    /// A `button` with text, interactive.
    pub fn button(path: &str, text: &str, rect: [f64; 4]) -> Self {
        let mut e = Self::new(path, "BUTTON", rect);
        e.text = Some(text.into());
        e.interactive = true;
        e
    }
    /// A plain probe leaf.
    pub fn probe(path: &str, rect: [f64; 4]) -> Self {
        let mut e = Self::new(path, "P", rect);
        e.probe = true;
        e
    }
    pub fn parent(mut self, path: &str) -> Self {
        self.parent = Some(path.into());
        self
    }
    pub fn z(mut self, z: i32) -> Self {
        self.z = z;
        self
    }
    pub fn text(mut self, text: &str) -> Self {
        self.text = Some(text.into());
        self
    }
    pub fn attr(mut self, key: &str, value: &str) -> Self {
        self.attrs.insert(key.into(), value.into());
        self
    }
    pub fn editable(mut self) -> Self {
        self.editable = true;
        self
    }
    pub fn file_zone(mut self) -> Self {
        self.file_zone = true;
        self
    }
    pub fn interactive(mut self) -> Self {
        self.interactive = true;
        self
    }
    pub fn draggable(mut self) -> Self {
        self.draggable = true;
        self
    }
    fn contains(&self, x: f64, y: f64) -> bool {
        let [rx, ry, w, h] = self.rect;
        x >= rx && x < rx + w && y >= ry && y < ry + h
    }
}

/// The two probe leaves every pointer page has (far apart, small, plain).
pub(super) fn probe_pair() -> Vec<PEl> {
    vec![
        PEl::probe("html:1>body:2>p:1", [100.0, 100.0, 60.0, 20.0]),
        PEl::probe("html:1>body:2>p:2", [400.0, 300.0, 60.0, 20.0]),
    ]
}

/// What the fake page answers to the pointer scripts and the `mouse` command.
///
/// Counting rule for `point_hooks`: every `POINT_SCRIPT` the fake answers counts (the calibration
/// of a tab asks two per probe pass). A test that wants a hook on "the second resolve of a click"
/// first makes one harmless call so the tab is calibrated, then sets `point_calls` to 0 and arms
/// the hooks: 1 is the first resolve of the call, 2 the one after the card, 3 the one after the
/// move.
pub(super) struct PointFake {
    pub els: Vec<PEl>,
    pub convention: Convention,
    /// `(innerWidth, innerHeight)`.
    pub view: (f64, f64),
    pub dpr: f64,
    /// `visualViewport.scale`.
    pub pinch: f64,
    /// `(outerWidth, outerHeight)`.
    pub outer: (f64, f64),
    /// What the clickable script lists: `(label, tag, [x, y, w, h], path)`.
    pub clickable: Vec<(String, String, [f64; 4], String)>,
    pub clickable_fails: bool,
    /// Every pointer script is refused.
    pub fails: bool,
    /// What the hover script answers instead of the element under the pointer.
    pub hover_override: Option<Option<String>>,
    /// `get box` answers by ref (`e3`).
    pub boxes: HashMap<String, [f64; 4]>,
    /// Where the pointer is (CSS px).
    pub cursor: (f64, f64),
    /// The path under the pointer when a button went down.
    pub down_at: Option<Option<String>>,
    /// Every `mouse` command that arrived: its words and values.
    pub log: Vec<String>,
    /// `(path, button)` of each click that completed.
    pub clicks: Vec<(String, String)>,
    /// `(from path, to path)` of each drop that completed.
    pub drops: Vec<(Option<String>, Option<String>)>,
    pub point_calls: usize,
    /// Every pointer script the gate sent.
    pub gate_evals: Vec<String>,
    pub point_hooks: HashMap<usize, CloseHookFake>,
    /// Runs when the first `mouse <sub>` arrives (`("up", hook)`).
    pub mouse_hook: Option<(String, CloseHookFake)>,
    /// The next `mouse <sub>` fails like this.
    pub fail_mouse: Option<(String, FailKind)>,
    /// The next `mouse <sub>` answers `input_not_delivered` (and is not otherwise run).
    pub not_delivered_next: Option<String>,
    /// The path under the pointer for each `mouse dblclick` that arrived.
    pub dblclicks: Vec<String>,
    // ---- a native HTML5 drag (a `draggable` element) ----
    /// The draggable element the button went down on.
    pub drag_src: Option<String>,
    /// The page started a native drag (`dragstart` was fired).
    pub drag_active: bool,
    /// The element the drag is over.
    pub drag_target: Option<String>,
    /// The drag recorder is installed (`DRAG_RECORDER_SCRIPT` ran).
    pub recorder_on: bool,
    /// The events the recorder holds, with their sequence numbers.
    pub drag_events: Vec<DragRec>,
    pub drag_seq: u64,
    /// The latest `dragstart`, kept outside the rolling buffer like the real recorder does.
    pub drag_start: Option<DragRec>,
    /// `DRAG_RECORDER_SCRIPT` answers `null`.
    pub recorder_fails: bool,
    /// `DRAG_EVENTS_SCRIPT` answers `null`.
    pub events_null: bool,
    /// Every drag event is reported on this path instead of its real target (a child or a parent).
    pub event_path_override: Option<String>,
    /// Added to the `clientX`, `clientY` of every drag event.
    pub event_offset: (f64, f64),
    /// `Escape` cancels the drag (it does not, most of the time).
    pub escape_cancels: bool,
    /// The drop is not reported to the page (no `drop`, no `dragend`).
    pub silent_drop: bool,
}

/// One drag event of the fake recorder.
#[derive(Clone, Debug)]
pub(super) struct DragRec {
    pub n: u64,
    pub kind: String,
    pub path: String,
    pub x: f64,
    pub y: f64,
}

/// The reply of Ardia to a command whose events the page did not get (measured: also during a
/// native drag, although the page did get them).
fn not_delivered(sent: &str, missing: &str) -> Result<Output, RunFailure> {
    refused(
        &json!({
            "success": false,
            "data": {"missing": [missing]},
            "error": format!("The {sent} was sent, but the page received none of its {missing} events."),
            "code": "input_not_delivered",
        })
        .to_string(),
    )
}

pub(super) type CloseHookFake = Box<dyn FnOnce(&mut State) + Send>;

impl Default for PointFake {
    fn default() -> Self {
        Self {
            els: Vec::new(),
            convention: Convention::Css,
            view: (1280.0, 800.0),
            dpr: 1.0,
            pinch: 1.0,
            outer: (1280.0, 880.0),
            clickable: Vec::new(),
            clickable_fails: false,
            fails: false,
            hover_override: None,
            boxes: HashMap::new(),
            cursor: (0.0, 0.0),
            down_at: None,
            log: Vec::new(),
            clicks: Vec::new(),
            drops: Vec::new(),
            point_calls: 0,
            gate_evals: Vec::new(),
            point_hooks: HashMap::new(),
            mouse_hook: None,
            fail_mouse: None,
            not_delivered_next: None,
            dblclicks: Vec::new(),
            drag_src: None,
            drag_active: false,
            drag_target: None,
            recorder_on: false,
            drag_events: Vec::new(),
            drag_seq: 0,
            drag_start: None,
            recorder_fails: false,
            events_null: false,
            event_path_override: None,
            event_offset: (0.0, 0.0),
            escape_cancels: false,
            silent_drop: false,
        }
    }
}

impl PointFake {
    /// A page with the two probes and these elements.
    pub fn with(els: Vec<PEl>) -> Self {
        let mut all = probe_pair();
        all.extend(els);
        Self {
            els: all,
            ..Self::default()
        }
    }

    fn top_at(&self, x: f64, y: f64) -> Option<&PEl> {
        self.els.iter().filter(|e| e.contains(x, y)).fold(
            None,
            |best: Option<&PEl>, e| match best {
                Some(b) if b.z > e.z => Some(b),
                _ => Some(e),
            },
        )
    }

    fn by_path(&self, path: &str) -> Option<&PEl> {
        self.els.iter().find(|e| e.path == path)
    }

    fn view_json(&self) -> Value {
        json!({"dpr": self.dpr, "scale": self.pinch, "ol": 0, "ot": 0, "iw": self.view.0, "ih": self.view.1})
    }

    fn el_json(e: &PEl) -> Value {
        let attr = |k: &str| e.attrs.get(k).map(String::as_str);
        json!({
            "tag": e.tag.to_uppercase(), "role": e.role, "label": e.label, "text": e.text,
            "type": attr("type"), "ac": attr("ac"), "name": attr("name"), "href": attr("href"),
            "target": attr("target"), "fi": e.form, "fa": attr("fa"), "sb": attr("sb"),
            "disabled": e.disabled, "ce": e.editable, "fl": e.file_zone, "pe": "auto", "cursor": attr("cursor").unwrap_or("auto"),
            "rect": e.rect, "path": e.path,
        })
    }

    fn is_ancestor(&self, maybe: &PEl, of: &PEl) -> bool {
        let mut cur = of.parent.clone();
        while let Some(p) = cur {
            if p == maybe.path {
                return true;
            }
            cur = self.by_path(&p).and_then(|e| e.parent.clone());
        }
        false
    }

    fn point_json(&self, x: f64, y: f64) -> String {
        let mut hits: Vec<&PEl> = self.els.iter().filter(|e| e.contains(x, y)).collect();
        hits.sort_by_key(|e| std::cmp::Reverse(e.z));
        let Some(top) = hits.first().copied() else {
            return "null".into();
        };
        let mut interactive: Option<&PEl> = None;
        let mut cur = Some(top);
        while let Some(e) = cur {
            if e.interactive {
                interactive = Some(e);
                break;
            }
            cur = e.parent.as_deref().and_then(|p| self.by_path(p));
        }
        let mut covered = false;
        if interactive.is_none() {
            for k in hits.iter().skip(1) {
                if k.interactive && !self.is_ancestor(k, top) {
                    interactive = Some(k);
                    covered = true;
                    break;
                }
            }
        }
        let mut chain: Vec<String> = hits.iter().map(|e| e.path.clone()).collect();
        chain.push("html:1>body:2".into());
        chain.push("html:1".into());
        chain.truncate(12);
        json!({
            "pt": [x, y],
            "view": self.view_json(),
            "top": Self::el_json(top),
            "interactive": interactive.map(Self::el_json),
            "chain": chain,
            "flags": {"iframe": top.frame, "shadow": Self::shadow_suspect(top, interactive, covered), "canvas": top.canvas, "covered": covered, "transform": top.transform},
        })
        .to_string()
    }

    /// What the point script's `shadow` flag says: an element that reports a shadow root, a custom
    /// element tag (a closed root hides itself), or a nameless leaf with no interactive ancestor.
    fn shadow_suspect(top: &PEl, interactive: Option<&PEl>, covered: bool) -> bool {
        let custom = |e: &PEl| e.tag.contains('-');
        let nameless_leaf = (interactive.is_none() || covered)
            && top.text.is_none()
            && top.label.is_none()
            && !top.frame
            && !top.canvas
            && !matches!(
                top.tag.to_uppercase().as_str(),
                "IMG"
                    | "INPUT"
                    | "SELECT"
                    | "TEXTAREA"
                    | "HR"
                    | "BR"
                    | "SVG"
                    | "VIDEO"
                    | "AUDIO"
                    | "CANVAS"
                    | "PROGRESS"
                    | "METER"
                    | "HTML"
                    | "BODY"
            )
            && top.rect[2] >= 4.0
            && top.rect[3] >= 4.0;
        top.shadow || custom(top) || interactive.is_some_and(custom) || nameless_leaf
    }

    fn probe_json(&self) -> String {
        let probes: Vec<Value> = self
            .els
            .iter()
            .filter(|e| e.probe)
            .map(|e| {
                let [x, y, w, h] = e.rect;
                json!({"path": e.path, "rect": e.rect, "c": [x + w / 2.0, y + h / 2.0]})
            })
            .collect();
        json!({"probes": probes, "win": {"sx": 0, "sy": 0, "ow": self.outer.0, "oh": self.outer.1}, "view": self.view_json()})
            .to_string()
    }

    fn clickable_json(&self) -> String {
        let list: Vec<Value> = self
            .clickable
            .iter()
            .map(|(label, tag, rect, path)| {
                let [x, y, w, h] = *rect;
                json!({"tag": tag, "label": label, "rect": rect, "c": [(x + w / 2.0).round(), (y + h / 2.0).round()], "path": path})
            })
            .collect();
        Value::Array(list).to_string()
    }

    /// Records a trusted drag event, when the recorder is installed.
    fn record(&mut self, kind: &str, path: String) {
        if !self.recorder_on {
            return;
        }
        self.drag_seq += 1;
        let path = self.event_path_override.clone().unwrap_or(path);
        let rec = DragRec {
            n: self.drag_seq,
            kind: kind.to_owned(),
            path,
            x: (self.cursor.0 + self.event_offset.0).round(),
            y: (self.cursor.1 + self.event_offset.1).round(),
        };
        if kind == "dragstart" {
            self.drag_start = Some(rec.clone());
        }
        self.drag_events.push(rec);
        if self.drag_events.len() > 30 {
            self.drag_events.remove(0);
        }
    }

    /// A move while a draggable element is pressed: the first one starts the native drag, each
    /// one is `dragenter` on a new element and `dragover` on the same one.
    fn drag_move(&mut self) {
        let Some(src) = self.drag_src.clone() else {
            return;
        };
        if !self.drag_active {
            self.drag_active = true;
            self.record("dragstart", src);
        }
        let target = self
            .top_at(self.cursor.0, self.cursor.1)
            .map(|e| e.path.clone());
        if let Some(target) = target {
            let kind = if self.drag_target.as_ref() == Some(&target) {
                "dragover"
            } else {
                "dragenter"
            };
            self.drag_target = Some(target.clone());
            self.record(kind, target);
        }
    }

    /// The release of a native drag: the page gets `drop` and `dragend`.
    fn drag_release(&mut self) {
        let src = self.drag_src.take().unwrap_or_default();
        let target = self
            .top_at(self.cursor.0, self.cursor.1)
            .map(|e| e.path.clone());
        if !self.silent_drop {
            if let Some(t) = target.clone() {
                self.record("drop", t);
            }
            self.record("dragend", src.clone());
        }
        self.drops.push((Some(src), target));
        self.drag_active = false;
        self.drag_target = None;
    }

    /// `press Escape` during a native drag: Ardia says the page got no `keydown`; the drag
    /// is cancelled only when `escape_cancels` says so.
    fn escape_in_drag(&mut self) -> Result<Output, RunFailure> {
        if self.escape_cancels {
            let src = self.drag_src.take().unwrap_or_default();
            self.record("dragend", src);
            self.drag_active = false;
            self.drag_target = None;
            self.down_at = None;
        }
        not_delivered("key press", "keydown")
    }

    fn events_json(&self) -> String {
        if !self.recorder_on || self.events_null {
            return "null".into();
        }
        let ev: Vec<Value> = self
            .drag_events
            .iter()
            .map(|e| json!({"n": e.n, "t": e.kind, "p": e.path, "x": e.x, "y": e.y}))
            .collect();
        let start = self
            .drag_start
            .as_ref()
            .map(|e| json!({"n": e.n, "t": e.kind, "p": e.path, "x": e.x, "y": e.y}));
        json!({"seq": self.drag_seq, "ev": ev, "start": start}).to_string()
    }

    fn hover_json(&self) -> String {
        // Measured: during a native drag the deepest `:hover` element stays `html`.
        if self.drag_active {
            return json!("html:1").to_string();
        }
        let path = match &self.hover_override {
            Some(over) => over.clone(),
            None => self
                .top_at(self.cursor.0, self.cursor.1)
                .map(|e| e.path.clone()),
        };
        json!(path).to_string()
    }
}

impl State {
    fn pointer_eval(&mut self, script: &str) -> Result<Output, RunFailure> {
        use super::pointer::scripts::{
            parse_point_script, CLICKABLE_SCRIPT, DRAG_EVENTS_SCRIPT, DRAG_RECORDER_SCRIPT,
            HOVER_SCRIPT, PROBE_SCRIPT,
        };
        self.pt.gate_evals.push(script.to_string());
        if self.pt.fails {
            return refused(
                r#"{"success":false,"data":null,"error":"eval is unavailable","code":"command_failed"}"#,
            );
        }
        let result = if let Some((x, y)) = parse_point_script(script) {
            self.pt.point_calls += 1;
            let n = self.pt.point_calls;
            if let Some(hook) = self.pt.point_hooks.remove(&n) {
                hook(self);
            }
            self.pt.point_json(x, y)
        } else if script == PROBE_SCRIPT {
            self.pt.probe_json()
        } else if script == CLICKABLE_SCRIPT {
            if self.pt.clickable_fails {
                return refused(
                    r#"{"success":false,"data":null,"error":"eval is unavailable","code":"command_failed"}"#,
                );
            }
            self.pt.clickable_json()
        } else if script == HOVER_SCRIPT {
            self.pt.hover_json()
        } else if script == DRAG_RECORDER_SCRIPT {
            if self.pt.recorder_fails {
                "null".into()
            } else {
                self.pt.recorder_on = true;
                json!({"seq": self.pt.drag_seq}).to_string()
            }
        } else if script == DRAG_EVENTS_SCRIPT {
            self.pt.events_json()
        } else {
            unreachable!("checked by is_pointer_gate_script")
        };
        ok(
            json!({"success": true, "data": {"origin": "https://shop.example", "result": result}, "error": null}),
        )
    }

    fn mouse(&mut self, sub: &str, rest: &[&str], values: &[&str]) -> Result<Output, RunFailure> {
        let mut words = vec!["mouse".to_owned(), sub.to_owned()];
        words.extend(rest.iter().map(|s| s.to_string()));
        words.extend(values.iter().map(|s| s.to_string()));
        self.act_sent.push(words.clone());
        self.pt.log.push(words.join(" "));
        if self.pt.not_delivered_next.as_deref() == Some(sub) {
            self.pt.not_delivered_next = None;
            return match sub {
                "up" => not_delivered("mouse up", "mouseup|pointerup"),
                "down" => not_delivered("mouse down", "mousedown|pointerdown"),
                "dblclick" => not_delivered("mouse dblclick", "dblclick"),
                _ => not_delivered("mouse move", "mousemove"),
            };
        }
        if self
            .pt
            .fail_mouse
            .as_ref()
            .is_some_and(|(name, _)| name == sub)
        {
            let (_, kind) = self.pt.fail_mouse.take().unwrap();
            return match kind {
                FailKind::Gone => {
                    self.up = false;
                    Ok(Output {
                        code: 2,
                        stdout: DAEMON_GONE.into(),
                        stderr: String::new(),
                    })
                }
                FailKind::Timeout => Err(RunFailure::TimedOut),
                FailKind::Garbage => Ok(Output {
                    code: 0,
                    stdout: "not json at all".into(),
                    stderr: String::new(),
                }),
            };
        }
        if self
            .pt
            .mouse_hook
            .as_ref()
            .is_some_and(|(name, _)| name == sub)
        {
            if let Some((_, hook)) = self.pt.mouse_hook.take() {
                hook(self);
            }
        }
        match sub {
            "move" => {
                let num = |i: usize| values.get(i).and_then(|v| v.parse::<f64>().ok());
                let (Some(x), Some(y)) = (num(0), num(1)) else {
                    return refused(
                        r#"{"success":false,"data":null,"error":"mouse move needs x and y","code":"command_failed"}"#,
                    );
                };
                self.pt.cursor = self.pt.convention.to_css(x, y);
                if self.pt.drag_src.is_some() {
                    self.pt.drag_move();
                    // Measured: Ardia says the page got none of the moves of a native drag.
                    return not_delivered("mouse move", "mousemove");
                }
                ok(json!({"success": true, "data": {"moved": true}, "error": null}))
            }
            "down" => {
                let under = self
                    .pt
                    .top_at(self.pt.cursor.0, self.pt.cursor.1)
                    .map(|e| (e.path.clone(), e.draggable));
                self.pt.drag_src = under
                    .as_ref()
                    .and_then(|(path, draggable)| draggable.then(|| path.clone()));
                self.pt.down_at = Some(under.map(|(path, _)| path));
                ok(json!({"success": true, "data": {"down": true}, "error": null}))
            }
            "up" => {
                if self.pt.drag_active {
                    self.pt.down_at = None;
                    self.pt.drag_release();
                    return not_delivered("mouse up", "mouseup|pointerup");
                }
                self.pt.drag_src = None;
                if let Some(from) = self.pt.down_at.take() {
                    let to = self
                        .pt
                        .top_at(self.pt.cursor.0, self.pt.cursor.1)
                        .map(|e| e.path.clone());
                    if from == to {
                        if let Some(path) = to {
                            self.pt
                                .clicks
                                .push((path, rest.first().copied().unwrap_or("left").to_owned()));
                        }
                    } else {
                        self.pt.drops.push((from, to));
                    }
                }
                ok(json!({"success": true, "data": {"up": true}, "error": null}))
            }
            "dblclick" => {
                let num = |i: usize| values.get(i).and_then(|v| v.parse::<f64>().ok());
                let (Some(x), Some(y)) = (num(0), num(1)) else {
                    return refused(
                        r#"{"success":false,"data":null,"error":"mouse dblclick needs x and y","code":"command_failed"}"#,
                    );
                };
                self.pt.cursor = self.pt.convention.to_css(x, y);
                if let Some(e) = self.pt.top_at(self.pt.cursor.0, self.pt.cursor.1) {
                    let path = e.path.clone();
                    self.pt.dblclicks.push(path);
                }
                ok(json!({"success": true, "data": {
                    "clicked": [x, y], "button": values.get(2).copied().unwrap_or("left"), "count": 2,
                    "changes": {"document": "same", "url": null, "title": null, "added": [], "removed": [], "changed": [], "network": [], "back": [], "rerendered": []},
                }, "error": null}))
            }
            _ => refused(
                r#"{"success":false,"data":null,"error":"unknown mouse command","code":"unknown_command"}"#,
            ),
        }
    }

    fn get_box(&mut self, target: &str) -> Result<Output, RunFailure> {
        let r = target.trim_start_matches('@');
        match self.pt.boxes.get(r) {
            Some([x, y, w, h]) => ok(
                json!({"success": true, "data": {"x": x, "y": y, "width": w, "height": h}, "error": null}),
            ),
            None => refused(
                r#"{"success":false,"data":null,"error":"Unknown ref: e999","code":"unknown_ref","remedy":"ardia browse snapshot -i"}"#,
            ),
        }
    }
}
