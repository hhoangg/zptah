//! What a Mono's sessions used, from the token counts the providers reported per turn
//! (`turnMetrics` on each transcript block). Read for `usage.recent` and the nightly check.
use super::Store;
use crate::mono::playbook::{sum_blocks, Tokens};

impl Store {
    /// What session `id`'s turns used since `since` (Unix ms).
    pub fn session_tokens_since(&self, id: i64, since: u64) -> Result<Tokens, String> {
        Ok(sum_blocks(&self.shared_blocks(id)?, since))
    }
}
