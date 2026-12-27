use crate::model::EventCause;
use crate::stand_in::Fixture;
use crate::{
    events::{EventItem, EventKind, SpaceEvent},
    model::WorkspaceRef,
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_core::test_support::repository;
use shoal_protocol::space_names::SpaceSelector;

fn reference(workspace: &crate::model::Workspace) -> WorkspaceRef {
    WorkspaceRef {
        id: workspace.id.clone(),
        name: workspace.name.clone(),
        branch: workspace.branch().cloned(),
    }
}

#[tokio::test]
async fn creation_infers_the_base_and_removal_moves_stacked_workspaces_down() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str, base: Option<&str>| {
        let manager = manager.daemon.clone();
        let (repo, name, base) = (repo.id.clone(), name.to_owned(), base.map(str::to_owned));
        async move {
            manager
                .create_workspace(&repo, name, base, None, None)
                .await
                .unwrap()
        }
    };
    let lower = create("lower", None).await;
    let middle = create("middle", Some("lower")).await;
    let upper = create("upper", Some("refs/heads/middle")).await;
    let commit = create(
        "commit",
        Some(lower.checkout.base().unwrap().commit.as_str()),
    )
    .await;
    assert_eq!(middle.base_writer().map(|base| &base.id), Some(&lower.id));
    assert_eq!(upper.base_writer().map(|base| &base.id), Some(&middle.id));
    assert_eq!(lower.base_worktree, None);
    assert_eq!(commit.base_worktree, None);
    let middle_workspace = (manager.spaces)
        .workspace(&manager.named("middle").await)
        .await
        .unwrap();
    let stacked: Vec<&shoal_ids::space_ids::SpaceId> = middle_workspace
        .stacked_writers()
        .map(|stacked| &stacked.id)
        .collect();
    assert_eq!(stacked, [&upper.id]);

    let compared =
        |workspace: &crate::model::Workspace| (workspace.checkout.base_ref()).map(str::to_owned);
    assert_eq!(compared(&upper).as_deref(), Some("refs/heads/middle"));
    // Each takes the place of the removed base: its base worktree and the
    // branch it compared with.
    for (removed, base, reference) in [
        (&middle, Some(lower.id.clone()), "refs/heads/lower"),
        (&lower, None, "refs/heads/main"),
    ] {
        manager
            .spaces
            .remove_selected(
                &*manager,
                &SpaceSelector::id(&removed.id),
                UnsavedWork::default(),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap();
        let upper = (manager.spaces)
            .workspace(&manager.named("upper").await)
            .await
            .unwrap();
        assert_eq!(upper.base_writer().map(|base| base.id.clone()), base);
        assert_eq!(compared(&upper).as_deref(), Some(reference));
    }

    let events = manager.space_events(None, 100).await.unwrap();
    let bases: Vec<_> = events
        .iter()
        .filter_map(|item| match item {
            EventItem::Event(event)
                if event.details.space_id == upper.id
                    && matches!(
                        event.details.kind(),
                        EventKind::Created | EventKind::BaseChanged
                    ) =>
            {
                Some((
                    event.details.kind(),
                    event.details.cause,
                    match &event.details.event {
                        SpaceEvent::Created { base_workspace, .. }
                        | SpaceEvent::BaseChanged { base_workspace, .. } => base_workspace.clone(),
                        _ => None,
                    },
                ))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        bases,
        [
            (EventKind::Created, None, Some(reference(&middle))),
            (
                EventKind::BaseChanged,
                Some(EventCause::Removed),
                Some(reference(&lower))
            ),
            (EventKind::BaseChanged, Some(EventCause::Removed), None),
        ]
    );
}

#[test]
fn a_base_replaces_only_the_base_the_workspace_still_builds_on() {
    use super::{Restacked, replace_base, stack_on};
    use shoal_ids::space_ids::SpaceId;
    use shoal_store::test_support::{migrated_with, seeds, write};
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    for id in ["stacked", "base", "next"] {
        seeds::ready_workspace(&tx, "repo", id, id).unwrap();
    }
    let [stacked, base, next] = ["stacked", "base", "next"].map(SpaceId::from);
    let [in_stacked, in_base, in_next] = [&stacked, &base, &next]
        .map(|space| shoal_store::spaces::worktree_of(&tx.state(), space).unwrap());
    stack_on(&tx, &stacked, &base, EventCause::Manual).unwrap();
    seeds::base_ref(&tx, &stacked, "refs/heads/base").unwrap();
    let cause = EventCause::Merged;
    let merged_head = "abc".into();
    let onto_main = Restacked {
        new_base: None,
        target: "refs/remotes/origin/main",
        merged_head: &merged_head,
    };
    // A restack onto a base workspace compares with its local branch,
    // whatever ref the rebase named.
    let onto_next = Restacked {
        new_base: Some(&in_next),
        ..onto_main
    };
    assert!(!replace_base(&tx, &in_stacked, &in_next, &onto_main, cause).unwrap());
    assert!(replace_base(&tx, &in_stacked, &in_base, &onto_next, cause).unwrap());
    // A retry of the first move finds the workspace moved and keeps it there.
    assert!(!replace_base(&tx, &in_stacked, &in_base, &onto_main, cause).unwrap());
    let based = crate::store::journal::base_of(&tx.state(), &stacked);
    let changed = crate::events::newest_of(&tx, &stacked, &[EventKind::BaseChanged]).unwrap();
    assert_eq!(
        (
            based.map(|base| base.id),
            crate::spaces::records::base_ref(&tx, &stacked),
            changed.and_then(|event| event.cause)
        ),
        (Some(next), Some("refs/heads/next".to_owned()), Some(cause))
    );
    let state = tx.state();
    let row = shoal_store::spaces::workspace_row(&state, &stacked).unwrap();
    assert_eq!(row.base().unwrap().merged_head, Some(merged_head));
}

#[test]
fn a_restack_after_a_manual_base_change_keeps_the_manual_choice() {
    use super::{BaseChoice, Restacked, choose_base, replace_base, stack_on};
    use shoal_ids::space_ids::SpaceId;
    use shoal_store::test_support::{migrated_with, seeds, write};
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    for id in ["stacked", "base"] {
        seeds::ready_workspace(&tx, "repo", id, id).unwrap();
    }
    let [stacked, base] = ["stacked", "base"].map(SpaceId::from);
    let [in_stacked, in_base] = [&stacked, &base]
        .map(|space| shoal_store::spaces::worktree_of(&tx.state(), space).unwrap());
    stack_on(&tx, &stacked, &base, EventCause::Manual).unwrap();
    let release = BaseChoice {
        worktree: None,
        reference: "refs/heads/release".into(),
        merged_head: None,
    };
    choose_base(&tx, &stacked, &release, EventCause::Manual).unwrap();

    let restacked = Restacked {
        new_base: None,
        target: "refs/remotes/origin/main",
        merged_head: &"abc".into(),
    };
    let sweep = replace_base(&tx, &in_stacked, &in_base, &restacked, EventCause::Pr);

    assert!(!sweep.unwrap());
    assert_eq!(
        crate::spaces::records::base_ref(&tx, &stacked).as_deref(),
        Some("refs/heads/release")
    );
}

#[test]
fn a_base_is_held_elsewhere_by_each_writer_that_works_in_another_worktree() {
    use crate::accesses::records::grant;
    use crate::model::Access;
    use shoal_ids::space_ids::SpaceId;
    use shoal_store::test_support::{migrated_with, seeds, write};
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    for id in ["stacked", "base", "holder", "reader"] {
        seeds::ready_workspace(&tx, "repo", id, id).unwrap();
    }
    let [stacked, base, holder, reader] =
        ["stacked", "base", "holder", "reader"].map(SpaceId::from);
    super::stack_on(&tx, &stacked, &base, EventCause::Manual).unwrap();
    let [in_stacked, in_base] =
        [&stacked, &base].map(|id| shoal_store::spaces::worktree_of(&tx.state(), id).unwrap());
    grant(&tx, &holder, &in_base, Access::Write, None);
    grant(&tx, &reader, &in_base, Access::Read, None);
    // Nothing builds on this one.
    grant(&tx, &holder, &in_stacked, Access::Write, None);

    assert_eq!(super::held_elsewhere(&tx.state()), [(holder, in_base)]);
}
