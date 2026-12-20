use std::sync::Arc;

use shoal_protocol::progress::ProgressChange;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::watches::Changes;

use crate::daemon::Manager;
use crate::daemon::test_support::{self, consumers::Consumers};
use crate::model::Space;
use crate::removal::{InspectionPolicy, UnsavedWork};

/// A changed chat beside `unrelated` others, each with an agent's
/// terminal status watch, and the watches of the machine-wide consumers.
struct Spaces {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    changed: Space,
    others: Vec<Space>,
    /// The IDs of the changed chat's executions.
    executions: Vec<String>,
    consumers: Consumers,
}

async fn spaces(unrelated: usize) -> Spaces {
    let (root, manager) = test_support::manager().await;
    let changed = test_support::chat(&manager, "changed", "chat", None, None).await;
    let mut others = Vec::new();
    for n in 0..unrelated {
        let name = format!("other-{n}");
        others.push(test_support::chat(&manager, &name, "chat", None, None).await);
    }
    let watched: Vec<_> = std::iter::once(&changed.id)
        .chain(others.iter().map(|space| &space.id))
        .collect();
    let consumers = Consumers::watch(&manager, &watched);
    let executions = shoal_store::executions(&manager.store.state(), &changed.id).unwrap();
    let executions = (executions.into_iter())
        .map(|execution| execution.id.to_string())
        .collect();
    Spaces {
        _root: root,
        manager,
        changed,
        others,
        executions,
        consumers,
    }
}

impl Spaces {
    /// Each consumer the commits `change` makes wake, with the keys its
    /// next pass rechecks: the changed space named `changed`, its
    /// executions `execution`, the root `root` and every other space
    /// `other`.
    async fn woken_by(
        &mut self,
        change: impl AsyncFnOnce(&Manager, &SpaceSelector),
    ) -> Vec<String> {
        change(&self.manager, &SpaceSelector::id(&self.changed.id)).await;
        (self.consumers.woken().into_iter())
            .map(|(name, changes)| {
                let rechecked = match changes {
                    Changes::Rebuild => "every input".to_owned(),
                    Changes::Keys(keys) => {
                        let mut keys: Vec<_> = (keys.into_iter())
                            .map(|(kind, key)| self.named(&format!("{kind} {}", key.as_str())))
                            .collect();
                        keys.sort();
                        keys.join(", ")
                    }
                };
                self.named(&format!("{name}: {rechecked}"))
            })
            .collect()
    }

    fn named(&self, text: &str) -> String {
        let named = text.replace(self.changed.id.as_str(), "changed");
        let named = named.replace(shoal_ids::space_ids::SpaceId::root().as_str(), "root");
        let named = (self.executions.iter()).fold(named, |named, execution| {
            named.replace(execution, "execution")
        });
        (self.others.iter()).fold(named, |named, other| {
            named.replace(other.id.as_str(), "other")
        })
    }
}

async fn status_line(manager: &Manager, selector: &SpaceSelector) {
    let change = ProgressChange::Status(Some("Reproduced".into()));
    (manager.spaces.set_progress(manager, selector, change))
        .await
        .unwrap();
}

async fn removal(manager: &Manager, selector: &SpaceSelector) {
    let removed = manager.spaces.remove_selected(
        manager,
        selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    );
    removed.await.unwrap();
}

#[tokio::test]
async fn a_status_line_wakes_its_space_s_consumers_however_many_spaces_exist() {
    let mut alone = spaces(1).await;
    let mut crowded = spaces(8).await;

    let woken = alone.woken_by(status_line).await;

    assert_eq!(
        woken,
        [
            "hub space reports: spaces changed",
            "terminal status of changed: space_progress changed",
        ]
    );
    assert_eq!(crowded.woken_by(status_line).await, woken);
}

#[tokio::test]
async fn a_removal_wakes_its_space_s_consumers_however_many_spaces_exist() {
    let mut alone = spaces(1).await;
    let mut crowded = spaces(8).await;

    let woken = alone.woken_by(removal).await;

    // Its execution's slot frees for admission, and its parent's summary
    // and keep-awake contribution lose it.
    let execution = "execution_registrations execution, executions execution, \
                     saved_work execution, spaces changed";
    assert_eq!(
        woken,
        [
            format!("admission: {execution}"),
            format!("open item listing: {execution}"),
            "keep awake: spaces changed, spaces root".to_owned(),
            "hub space reports: spaces changed, spaces root".to_owned(),
            "terminal status of changed: spaces changed".to_owned(),
        ]
    );
    assert_eq!(crowded.woken_by(removal).await, woken);
}
