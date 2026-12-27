use shoal_core::test_support::repository;
use shoal_protocol::agent::Agent;
use shoal_protocol::agent_tiers::{AgentTier, AgentTiers, ProfileSwitch};
use shoal_protocol::priority::Priority;
use shoal_protocol::protocol::SpaceChange;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::model::Repository;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::scope::Caller;
use crate::stand_in::Fixture;

fn own(profile: &str) -> SpaceAgentSettings {
    SpaceAgentSettings {
        tiers: Some(AgentTiers::new(vec![AgentTier::new(vec![
            Agent::unchecked(profile.to_owned()),
        ])])),
        switch: Some(ProfileSwitch::Harness),
        ..SpaceAgentSettings::default()
    }
}

async fn registered(manager: &Fixture) -> Repository {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    repo.await.unwrap()
}

#[tokio::test]
async fn set_keeps_agent_settings_only_with_the_rest_of_its_change() {
    let manager = Fixture::new().await;
    let repo = registered(&manager).await;
    let top = manager.chat("top", "chat", Some(&repo), None).await;
    let child = manager.spaces.create_workspace_below(
        &*manager,
        repo.id.clone().into(),
        "child".into(),
        None,
        Default::default(),
        top.id.clone(),
    );
    let child = child.await.unwrap();
    let selector = SpaceSelector::id(&child.id);
    let change = |priority| SpaceChange {
        priority,
        agent_settings: AgentSettingsChange::Set(own("codex")),
        ..SpaceChange::default()
    };

    let refused = (manager.spaces)
        .set_space(
            &*manager,
            &Caller::of_space(top.id.clone()),
            &selector,
            change(Some(Priority::URGENT)),
        )
        .await;
    assert!(refused.is_err());
    assert!(manager.spaces.own_agent_settings(&child.id).is_empty());

    (manager.spaces)
        .set_space(&*manager, Caller::root(), &selector, change(None))
        .await
        .unwrap();
    assert_eq!(manager.spaces.own_agent_settings(&child.id), own("codex"));
    let defaults = SpaceChange {
        agent_settings: AgentSettingsChange::Defaults,
        ..SpaceChange::default()
    };
    (manager.spaces)
        .set_space(&*manager, Caller::root(), &selector, defaults)
        .await
        .unwrap();
    assert!(manager.spaces.own_agent_settings(&child.id).is_empty());
}

#[tokio::test]
async fn a_restored_workspace_keeps_its_own_agent_settings() {
    let manager = Fixture::new().await;
    let repo = registered(&manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "tiered".into(), None, None, None)
        .await
        .unwrap();
    let spaces = &manager.spaces;
    (spaces.give_agent_settings(&workspace.id, &own("codex")))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    (spaces.remove_selected(
        &*manager.daemon,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let removed = spaces.removed_workspaces().await.unwrap();
    assert_eq!(removed[0].agent_settings, own("codex"));

    manager.restore_workspace(&selector).await.unwrap();
    assert_eq!(spaces.own_agent_settings(&workspace.id), own("codex"));
}
