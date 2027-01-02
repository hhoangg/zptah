//! The app actions about the Ardia profiles (accounts) a Mono may use: `browser.profiles`,
//! `browser.setDefaultProfile` and `browser.requestProfile`. Allowing another one is the owner's
//! decision: it is asked with one approval card, which only the computer can approve, and nothing
//! else a Mono can call adds a profile to its list.
use super::*;
use monocode_core::mono::bridge::Call;
use monocode_core::mono::browser::ardia::ArdiaProfile;
use monocode_core::mono::browser::copy::{ActionDesc, CardFacts};
use monocode_core::mono::browser::gate::APPROVAL_TIMEOUT;
use monocode_core::mono::browser::trust::approval::{self, Outcome, Request, UserAnswer};
use monocode_core::mono::browser::{self, MonoBrowser, ProfileRef};
use serde_json::{Value, json};

/// The tool name of the access card (one open per Mono).
pub(crate) const ACCESS_TOOL: &str = "browser.requestProfile";
/// The session of the access card: none, so the end of the turn that asked does not close it.
const CARD_SESSION: i64 = 0;

/// The id of the message that tells a Mono how its access card ended: this and the card's id.
const ANSWER: &str = "browser-profile-answer-";

/// Whether a queued message answers an access card. A reset drops these: the conversation that
/// asked is gone.
pub(super) fn is_answer(message_id: &str) -> bool {
    message_id.starts_with(ANSWER)
}

/// The new id of a message whose turn failed. It keeps what the old one says of its text: an answer
/// stays an answer, and a clicked choice never becomes words the user typed.
pub(super) fn retry_id(old: &str, new: String) -> String {
    let kind = if is_answer(old) {
        ANSWER
    } else if mono::is_choice(old) {
        mono::CHOICE_ID
    } else {
        ""
    };
    format!("{kind}{new}")
}

/// What the Mono is told when the card for `profile` ended with `outcome`; `None` when nobody is
/// to be told (the card was withdrawn: nobody could answer it any more).
fn answer_text(outcome: Outcome, profile: &ProfileRef, allowed: &[ProfileRef]) -> Option<String> {
    let name = format!("\"{}\" (id {})", label(profile), profile.id);
    let said = match outcome {
        Outcome::Answered(UserAnswer::AllowOnce | UserAnswer::AllowConversation) => format!(
            "The user approved your request: you may now use the Ardia profile {name}. Go on with the user's last request that needed it, and pass this profile to the browser tool."
        ),
        Outcome::Answered(UserAnswer::Deny) => {
            let others: Vec<String> = allowed
                .iter()
                .map(|p| format!("\"{}\"", label(p)))
                .collect();
            format!(
                "The user denied your request to use the Ardia profile {name}. Do not ask for it again. Tell the user, and offer to do it in a profile you may use: {}.",
                others.join(", ")
            )
        }
        Outcome::TimedOut => format!(
            "Nobody answered the card asking to use the Ardia profile {name}, so nothing changed. Do not ask again on your own: tell the user."
        ),
        Outcome::Withdrawn => return None,
    };
    Some(format!(
        "[Browser profile request]\nThis is a message from zptah, not from the user.\n{said}"
    ))
}

const NOT_IN_A_RUN: &str = "A habit run or heartbeat can not change which browser profile you use. Tell the user what you need.";

fn label(profile: &ProfileRef) -> String {
    let name = browser::prompt_name(&profile.name);
    if name.is_empty() {
        profile.id.clone()
    } else {
        name
    }
}

/// The one profile of `list` that `wanted` names, by id first, then by name without case.
fn find<'a>(list: &'a [ProfileRef], wanted: &str) -> Result<&'a ProfileRef, String> {
    if let Some(one) = list.iter().find(|p| p.id == wanted) {
        return Ok(one);
    }
    let named: Vec<&ProfileRef> = list
        .iter()
        .filter(|p| p.name.to_lowercase() == wanted.to_lowercase())
        .collect();
    match named.as_slice() {
        [one] => Ok(one),
        several => Err(format!(
            "\"{}\" {}. The profiles: {}.",
            browser::prompt_name(wanted),
            if several.is_empty() {
                "is not one of them"
            } else {
                "names more than one, so pass the id"
            },
            list.iter()
                .map(|p| format!("\"{}\" (id {})", label(p), p.id))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn listing(setting: &MonoBrowser) -> Value {
    let profiles: Vec<Value> = setting
        .allowed_profiles()
        .iter()
        .map(|p| json!({"id": p.id, "name": p.name, "default": p.id == setting.ardia_profile}))
        .collect();
    json!({"profiles": profiles})
}

impl Monos {
    pub(super) fn browser_profile_action(
        &mut self,
        call: Call,
        mono: Mono,
        cx: &mut Context<Self>,
    ) {
        let setting = self
            .roster
            .get(&mono.id)
            .and_then(|m| m.browser.clone())
            .unwrap_or_default();
        if call.action == "browser.profiles" {
            return self.finish_call(call, Ok(listing(&setting)), cx);
        }
        if self.running.contains_key(&call.session) {
            return self.finish_call(call, Err(NOT_IN_A_RUN.into()), cx);
        }
        let wanted = call.input["profile"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if wanted.is_empty() {
            return self.finish_call(call, Err("Name a profile: {profile}.".into()), cx);
        }
        if !setting.active() {
            let off = "Your browser is off. The user turns it on in your Browser settings.";
            return self.finish_call(call, Err(off.into()), cx);
        }
        if call.action == "browser.setDefaultProfile" {
            let allowed = setting.allowed_profiles();
            let result = find(&allowed, &wanted).cloned().map(|profile| {
                self.browser_edit_mono(&mono.id, cx, |b| {
                    b.set_default_profile(&profile.id, &profile.name)
                });
                json!({"default": {"id": profile.id, "name": profile.name}})
            });
            return self.finish_call(call, result, cx);
        }
        let session = call.session;
        let ops = self.browser_ui.ops.clone();
        cx.spawn(async move |this, cx| {
            let listed = cx
                .background_executor()
                .spawn(async move { ops.ardia_profiles().map_err(|why| why.message()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let result = listed
                    .and_then(|listed| this.ask_profile(&mono, session, &wanted, &listed, cx));
                this.finish_call(call, result, cx);
            });
        })
        .detach();
    }

    /// Shows the card that would let the Mono use the profile `wanted` names. Answered later:
    /// the call does not wait (an app call is cut off long before a card times out).
    fn ask_profile(
        &mut self,
        mono: &Mono,
        conversation: i64,
        wanted: &str,
        listed: &[ArdiaProfile],
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let list: Vec<ProfileRef> = listed
            .iter()
            .map(|p| ProfileRef {
                id: p.id.clone(),
                name: p.name.clone(),
            })
            .collect();
        let profile = find(&list, wanted)?.clone();
        if !browser::valid_ardia_profile(&profile.id) {
            return Err("That profile has an id zptah can not use.".into());
        }
        let allowed = self
            .roster
            .get(&mono.id)
            .and_then(|m| m.browser.as_ref())
            .is_some_and(|b| b.allows_profile(&profile.id));
        if allowed {
            return Ok(json!({"status": "allowed"}));
        }
        let queue = approval::queue_for(&mono.id);
        if queue.pending().iter().any(|c| c.tool == ACCESS_TOOL) {
            return Err(
                "A card asking for a browser profile is already open. Wait for the user's answer."
                    .into(),
            );
        }
        if !queue.can_ask(CARD_SESSION) {
            return Err("Nobody can answer an approval card right now.".into());
        }
        let (who, name) = (mono.label(), label(&profile));
        // Two profiles may share a name: the card says which.
        let which = format!("\"{name}\" ({})", profile.id);
        let mut facts = CardFacts::new(
            &who,
            "Ardia",
            ActionDesc::App {
                en: format!("use the Ardia profile {which}"),
                vi: format!("dùng profile Ardia {which}"),
                lines_en: vec![format!(
                    "{who} can then browse and act with every account signed in in that profile."
                )],
                lines_vi: vec![format!(
                    "Sau đó {who} có thể duyệt và thao tác bằng mọi tài khoản đã đăng nhập trong profile đó."
                )],
            },
            Vec::new(),
        );
        facts.access_grant = true;
        let request = Request {
            mono_id: mono.id.clone(),
            session_id: CARD_SESSION,
            tool: ACCESS_TOOL.into(),
            tab: None,
            facts,
            screenshot: None,
            offer_conversation: false,
        };
        let card = approval::new_card_id();
        // The ask blocks until the card is answered or gives up: on its own thread, not on a
        // worker of the app.
        let (answered, answer) = async_channel::bounded(1);
        let asked = card.clone();
        std::thread::spawn({
            let card = card.clone();
            move || {
                let outcome = queue
                    .ask_as(card, request, APPROVAL_TIMEOUT, APPROVAL_TIMEOUT, || {})
                    .1;
                let _ = answered.try_send(outcome);
            }
        });
        let id = mono.id.clone();
        cx.spawn(async move |this, cx| {
            // Looked at on the app's own clock: the asking thread never wakes the app itself.
            let outcome = loop {
                match answer.try_recv() {
                    Ok(outcome) => break outcome,
                    Err(async_channel::TryRecvError::Closed) => return,
                    Err(async_channel::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(200))
                            .await
                    }
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.browser_access_answered(&id, conversation, &asked, &profile, outcome, cx)
            });
        })
        .detach();
        Ok(json!({"status": "asked", "card": card}))
    }

    /// The access card of `conversation` ended: an approval is applied, and the conversation is
    /// woken with what happened, unless the Mono was deleted or reset since it asked. A Mono in
    /// a turn gets it after that turn; as the app's own message it carries no words of the user.
    pub fn browser_access_answered(
        &mut self,
        id: &str,
        conversation: i64,
        card: &str,
        profile: &ProfileRef,
        outcome: Outcome,
        cx: &mut Context<Self>,
    ) {
        let Some(mono) = self.roster.get(id) else {
            return;
        };
        let approved = matches!(
            outcome,
            Outcome::Answered(UserAnswer::AllowOnce | UserAnswer::AllowConversation)
        );
        monocode_core::mobile::audit::record_app_action(
            ACCESS_TOOL,
            &mono.label(),
            &format!("{} ({})", label(profile), profile.id),
            if approved { "approved" } else { "not approved" },
        );
        let same_conversation = mono.session_id == Some(conversation);
        if approved {
            self.browser_edit_mono(id, cx, |b| b.allow_profile(&profile.id, &profile.name));
            self.browser_refresh(cx);
        }
        let allowed = self
            .roster
            .get(id)
            .and_then(|m| m.browser.as_ref())
            .map(|b| b.allowed_profiles())
            .unwrap_or_default();
        let Some(text) = answer_text(outcome, profile, &allowed).filter(|_| same_conversation)
        else {
            return;
        };
        let message = format!("{ANSWER}{card}");
        let queued = self
            .roster
            .get(id)
            .is_some_and(|m| m.outbox.iter().any(|q| q.id == message));
        if !queued {
            self.enqueue_with(id, message, text, Vec::new(), true, cx);
            self.ensure_chat(id, cx);
        }
    }
}
