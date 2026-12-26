use super::{Manager, commit, install_test_script, repository};
use crate::model::Repository;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Admit what the agent queue admits, seed builds among it, as the daemon's
/// dispatcher does, until the returned task is dropped.
pub(crate) fn admitting(manager: &std::sync::Arc<Manager>) -> AbortOnDrop {
    let dispatching = crate::daemon::queued_starts::run(manager.agents.clone(), manager.clone());
    AbortOnDrop(tokio::spawn(dispatching))
}

pub(crate) struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) const NO_PRESSURE: &str =
    "[machine.overload.memory]\nenabled = false\n[machine.overload.disk]\nenabled = false\n";

/// Warms the copy cache `out` by running `seed.sh`.
pub(crate) const SEED: &str = "setup.caches = ['out']\n[caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['out']\n";

pub(crate) async fn output_seed(manager: &std::sync::Arc<Manager>, root: &Path) -> Repository {
    super::configure(manager, NO_PRESSURE).await;
    let (_, repo) = seeded(manager, root, "#!/bin/sh\nmkdir -p out/seed\n").await;
    let _admission = admitting(manager);
    manager.repositories.refresh_seeds(&**manager).await;
    repo
}

/// A repository whose checkout configures `script` as its seed.
pub(crate) async fn seeded(manager: &Manager, root: &Path, script: &str) -> (PathBuf, Repository) {
    let checkout = repository(root, "repo");
    let path = checkout.join("seed.sh");
    install_test_script(&path, script);
    fs::write(checkout.join(".shoal.toml"), SEED).unwrap();
    for file in ["seed.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    (checkout, repo)
}
