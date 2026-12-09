use std::collections::HashMap;

use super::Decoding;
use crate::model::{Completion, EventCause, HoldPlacer};
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::space_state::{AgentStage, Claim, Presence};
use shoal_protocol::state::ExecutionState;
use shoal_protocol::transfer::MovePhase;
use shoal_refs::CommitId;
use shoal_store::test_support::queries::statements_run;
use shoal_store::test_support::read_with;
use shoal_store::test_support::seeds;

#[tokio::test]
async fn a_workspace_s_state_reads_its_holds_and_commands() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let selected = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .acquire_hold(&*manager, &selected, "notes".into(), None, HoldPlacer::User)
        .await
        .unwrap();
    let id = workspace.id.clone();
    (manager.store)
        .write(move |db| seeds::bare_execution(db, "build", &id, ExecutionState::Running))
        .await
        .unwrap();
    let state = manager.spaces.space(&selected).await.unwrap().space_state;
    assert_eq!(state.presence, Presence::Ready);
    assert_eq!(state.agent, AgentStage::None);
    assert_eq!(state.retention, [Claim::Held, Claim::RunningCommands]);
}

#[tokio::test]
async fn a_chat_that_a_move_carries_is_moving() {
    let manager = Fixture::new().await;
    let chat = manager.chat("audit", "chat", None, None).await;
    let id = chat.id.clone();
    (manager.store)
        .write(move |db| crate::spaces::export::records::tests::moving(db, &id))
        .await
        .unwrap();
    let selected = SpaceSelector::id(&chat.id);
    let state = manager.spaces.space(&selected).await.unwrap().space_state;
    assert_eq!(
        state.presence,
        Presence::Moving {
            phase: MovePhase::Packing
        }
    );
}

/// The spaces `child-0` to `child-4` below `parent`, whose work is done
/// with cleanup, and a command that runs in `child-0`.
async fn children_of_a_done_parent(manager: &Fixture) -> (SpaceId, Vec<SpaceId>) {
    let parent = SpaceId::from("parent");
    let children: Vec<SpaceId> = (0..5)
        .map(|n| SpaceId::from(format!("child-{n}").as_str()))
        .collect();
    let (seeded, below) = (parent.clone(), children.clone());
    (manager.store)
        .write(move |tx| {
            seeds::bare_space(tx, &seeded)?;
            for child in &below {
                seeds::bare_space(tx, child)?;
                seeds::parent(tx, child, &seeded)?;
            }
            let completion = Completion {
                head: CommitId::from("0123456789abcdef0123456789abcdef01234567"),
                cleanup: true,
                integrated: false,
                results: Vec::new(),
                summary: None,
                error: None,
            };
            crate::spaces::done::rows::write(tx, &seeded, &completion, EventCause::Manual)?;
            seeds::bare_execution(tx, "build", &below[0], ExecutionState::Running)
        })
        .await
        .unwrap();
    (parent, children)
}

#[tokio::test]
async fn a_read_of_several_spaces_gives_each_the_state_it_has_alone() {
    let manager = Fixture::new().await;
    let (parent, children) = children_of_a_done_parent(&manager).await;
    let ids: Vec<SpaceId> = std::iter::once(parent).chain(children).collect();
    let (records, read) = (manager.spaces.records.clone(), ids.clone());
    let (together, alone) = (manager.store)
        .read(move |db| {
            let together = super::states(db, &*records, &read, Decoding::Shown)?;
            let alone = (read.iter())
                .map(|id| {
                    Ok((
                        id.clone(),
                        super::state(db, &*records, id, Decoding::Shown)?,
                    ))
                })
                .collect::<anyhow::Result<HashMap<_, _>>>()?;
            Ok((together, alone))
        })
        .await
        .unwrap();
    assert_eq!(together, alone);
    let ancestor = Claim::AncestorCompleted {
        id: ids[0].clone(),
        name: "parent".parse().unwrap(),
    };
    assert_eq!(
        together[&ids[1]].retention,
        [ancestor.clone(), Claim::RunningCommands]
    );
    assert_eq!(together[&ids[2]].retention, [ancestor]);
}

#[tokio::test]
async fn reading_more_spaces_runs_no_more_statements() {
    let manager = Fixture::new().await;
    let (parent, children) = children_of_a_done_parent(&manager).await;
    let mut db = rusqlite::Connection::open(manager.paths.state.join("state.db")).unwrap();
    let records = manager.spaces.records.clone();
    let (one, all) = (&children[..1], [&[parent][..], &children].concat());
    let (_, alone) = statements_run(&mut db, |db| {
        let read = read_with(db, crate::migrations::TESTED).unwrap();
        super::states(&read, &*records, one, Decoding::Shown).unwrap()
    });
    let (_, together) = statements_run(&mut db, |db| {
        let read = read_with(db, crate::migrations::TESTED).unwrap();
        super::states(&read, &*records, &all, Decoding::Shown).unwrap()
    });
    assert_eq!(together, alone);
}
