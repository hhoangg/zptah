//! A conversation's queue for paired devices (capability `messageQueue`): it travels as
//! `queue` in the conversation's state, and `conversation.waitingEdit`, `waitingRemove` and
//! `waitingSend` change one message of it through the desktop's own queue code.
use super::*;
use monocode_core::mobile::queue::Action;

impl Shell {
    /// Adds `queue` to the state of a conversation whose queue is known: `null` when nothing
    /// waits. It is left out while that is not known (a saved queue still loading, or one of a
    /// remote session that is not open), so a device keeps what it has. The old QUIC phone
    /// gets no field, as with `cloud` and `approvals`.
    pub(super) fn mobile_queue_field(
        &self,
        target: &Target,
        device: &DeviceContext,
        fields: &mut Map<String, Value>,
        cx: &App,
    ) {
        if device.kind != policy::DeviceKind::Web {
            return;
        }
        let queue = match target {
            Target::Session(id) => match self
                .sessions
                .get(id)
                .map(|view| view.read(cx))
                .filter(|view| view.mobile_queue_ready())
            {
                Some(view) => Some(view.mobile_queue()),
                None => (self.mobile_saved_queue_waits(*id) == Some(false))
                    .then(monocode_core::mobile::queue::Queue::default),
            },
            Target::Mono(mono) => self
                .monos
                .as_ref()
                .map(|monos| monos.read(cx).mobile_queue(mono, cx)),
            Target::Chief => None,
        };
        if let Some(queue) = queue {
            let value = if queue.items.is_empty() {
                Value::Null
            } else {
                json!(queue)
            };
            fields.insert("queue".into(), value);
        }
    }

    /// Whether the saved queue of a session holds a message; `None` when it cannot be read.
    fn mobile_saved_queue_waits(&self, id: i64) -> Option<bool> {
        let state = locked(&self.store).ok()?.follow_ups(id).ok()?;
        Some(!state.messages.is_empty())
    }

    /// Opens a session that has a saved queue and is not loaded, so a device that reads it
    /// sees the queue. A saved queue loads paused, so this sends nothing. A remote session
    /// is left alone: loading it would connect to its Host.
    pub(super) fn mobile_open_queue(&mut self, target: &Target, cx: &mut Context<Self>) {
        let Target::Session(id) = target else {
            return;
        };
        if self
            .sessions
            .get(id)
            .is_some_and(|view| view.read(cx).mobile_queue_ready())
        {
            return;
        }
        if self.mobile_saved_queue_waits(*id) == Some(true)
            && let Some(view) = self.ensure_session(*id, cx)
        {
            view.update(cx, |view, cx| view.mobile_load_queue(cx));
        }
    }

    /// `conversation.waitingEdit`, `waitingRemove` and `waitingSend`. The answer's `outcome` says
    /// whether anything changed.
    pub(super) fn mobile_queue_command(
        &mut self,
        request: &Request,
        cx: &mut Context<Self>,
    ) -> Result<Value, Failure> {
        // The host already refuses a read-only device; the app does not rely on it.
        if request.device.permission != policy::Permission::Control {
            return Err(policy::Code::ReadOnly.failure());
        }
        let params = &request.params;
        let conversation = string(params, "conversationId").unwrap_or_default();
        let target = self.mobile_target(&conversation, &request.device, cx)?;
        let message = string(params, "messageId").ok_or("Invalid mobile parameters")?;
        let version = string(params, "version").ok_or("Invalid mobile parameters")?;
        let action = match request.method.as_str() {
            "conversation.waitingEdit" => {
                let text = params["text"]
                    .as_str()
                    .ok_or("Invalid mobile parameters")?
                    .trim();
                // Empty text is left to the queue: a message with files may have none.
                if text.len() > MAX_MESSAGE {
                    return Err("Enter a message under 100,000 characters".into());
                }
                Action::Edit(text.to_owned())
            }
            "conversation.waitingRemove" => Action::Remove,
            "conversation.waitingSend" => Action::Send,
            _ => return Err("Unsupported mobile command".into()),
        };
        let outcome = match target {
            Target::Session(id) => {
                let view = self
                    .ensure_session(id, cx)
                    .ok_or("Session is no longer available")?;
                if !view.read(cx).mobile_queue_ready() {
                    view.update(cx, |view, cx| view.load(cx));
                    return Err("This conversation is still opening on desktop; try again".into());
                }
                view.update(cx, |view, cx| {
                    view.mobile_queue_action(&message, &version, action, cx)
                })
            }
            Target::Mono(mono) => self
                .monos
                .clone()
                .ok_or("Mono is no longer available")?
                .update(cx, |monos, cx| {
                    monos.mobile_queue_action(&mono, &message, &version, action, cx)
                }),
            Target::Chief => return Err(policy::Code::UnsupportedTarget.failure()),
        };
        self.schedule_mobile_push(cx);
        Ok(json!({"sessionId": conversation, "outcome": outcome}))
    }
}
