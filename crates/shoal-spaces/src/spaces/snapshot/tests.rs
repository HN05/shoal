use crate::model::HoldPlacer;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::space_state::{AgentStage, Claim, Presence};
use shoal_protocol::state::ExecutionState;
use shoal_protocol::transfer::MovePhase;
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
        .write(move |db| seeds::moving(db, &id))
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
