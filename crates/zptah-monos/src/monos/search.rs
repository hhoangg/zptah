use super::*;

/// What opening a global search hit on a Mono's session did.
pub enum SearchOpen {
    /// The Mono is open and this is the view of the session (for a Single Mono, or a thread whose
    /// view is loaded).
    View(Entity<Conversation>),
    /// The session is a thread that is not loaded: the Mono is open and the thread page was asked
    /// for (`open_thread_page`), scrolled to the hit's row.
    Routed,
    /// The session belongs to no Mono.
    Unknown,
}
impl SearchOpen {
    pub fn view(self) -> Option<Entity<Conversation>> {
        match self {
            Self::View(view) => Some(view),
            _ => None,
        }
    }
    pub fn is_known(&self) -> bool {
        !matches!(self, Self::Unknown)
    }
}

impl Monos {
    /// The loaded views of every Mono's threads. The unloaded ones are found by the global
    /// search through the transcript search cache, which indexes thread sessions too.
    pub fn search_conversations(&self) -> Vec<Entity<Conversation>> {
        self.chats
            .values()
            .chain(self.running.values().map(|r| &r.view))
            .cloned()
            .collect()
    }
    /// Opens the Mono that owns `session`. A thread of a Threads Mono is resolved through the
    /// `session_id` index (loaded or not) and opened with its page, scrolled to `row`.
    pub fn open_search_session(
        &mut self,
        session: i64,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SearchOpen {
        let Some(id) = self.mono_of_session(session).map(|m| m.id.clone()) else {
            return SearchOpen::Unknown;
        };
        self.open(&id, window, cx);
        let thread = self
            .thread_of_session(session)
            .filter(|live| live.mono == id)
            .and_then(|live| live.thread)
            .filter(|_| self.is_threads(&id));
        if let Some(thread) = thread {
            self.open_thread_page(&id, &thread, row, cx);
            return match self.chats.get(&session).cloned() {
                Some(view) => SearchOpen::View(view),
                None => SearchOpen::Routed,
            };
        }
        match self
            .chats
            .get(&session)
            .cloned()
            .or_else(|| self.single_chat(&id).cloned())
        {
            Some(view) => SearchOpen::View(view),
            None => SearchOpen::Unknown,
        }
    }
}
