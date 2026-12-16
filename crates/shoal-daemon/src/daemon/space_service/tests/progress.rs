use crate::daemon::Manager;
use crate::daemon::scope::Access;
use shoal_protocol::progress::ProgressChange;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    daemon::{
        scope::{self, Caller},
        test_support::{manager, repository},
    },
    model::Workspace,
    protocol::AgentMethod,
};

/// A workspace for each of `names`, in one repository.
async fn workspaces<const N: usize>(
    manager: &Manager,
    temp: &tempfile::TempDir,
    names: [&str; N],
) -> [Workspace; N] {
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut created = Vec::new();
    for name in names {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        created.push(workspace);
    }
    created.try_into().unwrap()
}

#[tokio::test]
async fn scoped_callers_set_only_their_own_progress_read_below_and_unblock_below() {
    let (temp, manager) = manager().await;
    let [own, other] = workspaces(&manager, &temp, ["own", "other"]).await;
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: own.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&own.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let allowed = async |method: &mut AgentMethod| {
        scope::authorize(&manager, Some(&"scope".into()), method)
            .await
            .is_ok()
    };
    let sleep = |space: &Workspace, sleep, interrupt| AgentMethod::Sleep {
        space: SpaceSelector::id(&space.id),
        sleep,
        timer: None,
        interrupt,
    };
    let manual = Some(crate::state::Sleep::Manual);
    assert!(allowed(&mut sleep(&child, manual, true)).await);
    assert!(allowed(&mut sleep(&own, None, false)).await);
    assert!(!allowed(&mut sleep(&other, manual, false)).await);
    assert!(!allowed(&mut sleep(&other, manual, true)).await);
    assert!(allowed(&mut sleep(&own, manual, false)).await);
    assert!(!allowed(&mut sleep(&own, manual, true)).await);
    let set = |space: &Workspace| AgentMethod::SetProgress {
        space: SpaceSelector::id(&space.id),
        change: ProgressChange::Status(Some("Working".into())),
    };
    let read = |space: &Workspace| AgentMethod::Progress {
        space: SpaceSelector::id(&space.id),
    };
    assert!(allowed(&mut set(&own)).await);
    assert!(!allowed(&mut set(&child)).await);
    assert!(allowed(&mut read(&own)).await);
    assert!(allowed(&mut read(&child)).await);
    assert!(!allowed(&mut read(&other)).await);
    // A coordinator removes what blocks a space below, and only removes.
    let blocker = shoal_protocol::progress::Blocker::Issue("7".parse().unwrap());
    let unblock = |space: &Workspace| AgentMethod::SetProgress {
        space: SpaceSelector::id(&space.id),
        change: ProgressChange::RemoveBlocker {
            blocker: blocker.clone(),
            step: None,
        },
    };
    let block = AgentMethod::SetProgress {
        space: SpaceSelector::id(&child.id),
        change: ProgressChange::AddBlocker {
            blocker: blocker.clone(),
            step: None,
            reason: "Needs it".into(),
        },
    };
    assert!(allowed(&mut unblock(&child)).await);
    assert!(!allowed(&mut unblock(&other)).await);
    assert!(!allowed(&mut { block }).await);
}
