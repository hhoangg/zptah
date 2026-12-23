//! How a new session starts: the New buttons and Cmd+T create a chat straight away, and the
//! providers a new session can use are the ones installed and not hidden for the project.
use super::*;

/// The providers the model picker would show for this project: not hidden for it,
/// and installed once that is known (`None` while the CLIs are not probed yet, so
/// the list does not shrink and jump when they are found).
pub(super) fn new_session_providers(hidden: &[String], installed: Option<&[Kind]>) -> Vec<Kind> {
    Kind::ALL
        .into_iter()
        .filter(|kind| {
            !hidden.iter().any(|id| id == kind.id())
                && installed.is_none_or(|installed| installed.contains(kind))
        })
        .collect()
}

impl Shell {
    /// Cmd+T and the New buttons: open a chat of the default provider.
    pub(super) fn request_new_session(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.new_chat(cx);
    }

    /// The same from a folder's New session row; the session joins the folder.
    pub(super) fn request_new_session_in_folder(
        &mut self,
        folder: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_in_folder(folder, cx);
    }

    /// Where the CLIs are looked for is the picker's: an installed CLI, or one
    /// still unknown. Resolving scans the disk, so it happens in the background.
    pub(super) fn probe_installed_providers(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let work = cx.background_executor().spawn(async {
            Kind::ALL
                .into_iter()
                .filter(|kind| monocode_core::provider::resolve(*kind).is_some())
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let installed = work.await;
            let _ = this.update(cx, |this, cx| {
                this.installed_providers = Some(installed);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn every_provider_is_listed_before_availability_is_probed() {
        assert_eq!(new_session_providers(&[], None), Kind::ALL.to_vec());
    }

    #[test]
    fn only_installed_providers_are_kept_once_probed() {
        assert_eq!(
            new_session_providers(&[], Some(&[Kind::Codex])),
            vec![Kind::Codex]
        );
    }

    #[test]
    fn a_provider_hidden_for_the_project_is_excluded() {
        let hidden = vec!["codex".to_owned()];
        assert!(!new_session_providers(&hidden, None).contains(&Kind::Codex));
        assert!(!new_session_providers(&hidden, Some(&Kind::ALL)).contains(&Kind::Codex));
        assert!(new_session_providers(&hidden, None).contains(&Kind::Claude));
    }

    #[gpui::test]
    fn a_new_session_request_creates_a_chat_without_asking(cx: &mut TestAppContext) {
        let (window, _, _) = crate::shell::tests::window(cx);
        let before = window
            .update(cx, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        window
            .update(cx, |shell, window, cx| {
                shell.request_new_session(window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.session_summaries.len(), before + 1);
                let id = shell.workspace.active.unwrap();
                crate::shell::surface_tests::assert_chat(shell, id);
            })
            .unwrap();
    }
}
