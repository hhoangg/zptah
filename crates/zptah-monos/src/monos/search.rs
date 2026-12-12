use super::*;

impl Monos {
    pub fn search_conversations(&self) -> Vec<Entity<Conversation>> {
        self.chats
            .values()
            .chain(self.running.values().map(|r| &r.view))
            .cloned()
            .collect()
    }
    pub fn open_search_session(
        &mut self,
        session: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Conversation>> {
        let id = self.mono_of_session(session)?.id.clone();
        self.open(&id, window, cx);
        // A thread's own session is shown by its thread page (a Threads surface); until then it
        // is the view the Mono has loaded for it.
        self.chats
            .get(&session)
            .cloned()
            .or_else(|| self.single_chat(&id).cloned())
    }
}
