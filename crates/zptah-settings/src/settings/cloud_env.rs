//! What Settings > Remote reaches outside the window: the store that holds the Docker
//! accounts and project settings, Docker Hub, `gh`, and the home folder. The shell hands the
//! store over in [`super::SettingsContext`]; everything else comes from [`CloudServices`],
//! which tests replace with fakes through `cx.set_global`.
use crate::runtime::Database;
use gpui::{App, Global};
use monocode_core::{
    codespaces::{GhRunner, SystemGh},
    docker_accounts::{DockerHub, SystemDockerHub},
    sandboxes::{SbxRunner, SystemSbx},
};
use std::{path::PathBuf, sync::Arc};

/// The native store, as Settings gets it from the shell. Equal while it is the same store.
#[derive(Clone)]
pub struct StoreHandle(pub Database);

impl std::fmt::Debug for StoreHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StoreHandle")
    }
}
impl PartialEq for StoreHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(any(test, feature = "test-support"))]
struct Offline;
#[cfg(any(test, feature = "test-support"))]
impl DockerHub for Offline {
    fn exchange(
        &self,
        _: &str,
        _: &str,
    ) -> Result<monocode_core::docker_accounts::Secret, monocode_core::docker_accounts::ExchangeError>
    {
        Err(monocode_core::docker_accounts::ExchangeError::Network(
            "offline".into(),
        ))
    }
}
#[cfg(any(test, feature = "test-support"))]
impl SbxRunner for Offline {
    fn run(
        &self,
        _: &[String],
        _: Option<&str>,
    ) -> Result<monocode_core::sandboxes::SbxOutput, String> {
        Err("sbx is not installed".into())
    }
}
#[cfg(any(test, feature = "test-support"))]
impl GhRunner for Offline {
    fn run(
        &self,
        _: &[String],
        _: Option<&str>,
    ) -> Result<monocode_core::codespaces::GhOutput, String> {
        Err("gh is not installed".into())
    }
}

/// Finds a program by name. Shared and `Send` so tests can give each window its own.
pub type Resolver = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// The outside world of the Cloud page.
#[derive(Clone)]
pub struct CloudServices {
    /// Exchanges a Docker personal access token for an access token.
    pub hub: Arc<dyn DockerHub>,
    pub gh: Arc<dyn GhRunner>,
    /// Runs `sbx`, as a Docker account when asked to.
    pub sbx: Arc<dyn SbxRunner>,
    pub home: Option<PathBuf>,
    /// Finds a program the way a GUI app must (a short `PATH`).
    pub resolve: Resolver,
}
impl Global for CloudServices {}

impl CloudServices {
    #[cfg_attr(any(test, feature = "test-support"), allow(dead_code))]
    pub(crate) fn system() -> Self {
        Self {
            hub: Arc::new(SystemDockerHub),
            gh: Arc::new(SystemGh),
            sbx: Arc::new(SystemSbx),
            home: monocode_core::accounts::home(),
            resolve: Arc::new(monocode_core::scm::resolve_gui_binary),
        }
    }

    /// The installed services, or the real ones (in tests, ones that reach nothing).
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_else(|| {
            #[cfg(any(test, feature = "test-support"))]
            {
                Self::offline()
            }
            #[cfg(not(any(test, feature = "test-support")))]
            {
                Self::system()
            }
        })
    }

    /// Reaches nothing: the default in tests that install no fakes.
    #[cfg(any(test, feature = "test-support"))]
    fn offline() -> Self {
        Self {
            hub: Arc::new(Offline),
            gh: Arc::new(Offline),
            sbx: Arc::new(Offline),
            home: None,
            resolve: Arc::new(|_| None),
        }
    }
}
