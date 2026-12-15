use super::*;
use crate::stand_in::Fixture;
use anyhow::Context;
use shoal_daemon_base::claims::Wanted;

#[tokio::test]
async fn an_active_creation_refuses_a_lifecycle_reservation_in_every_reservable_state() -> Result<()>
{
    let fixture = Fixture::new().await;
    let repo = fixture.repository("repo").await;
    let workspace = fixture
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await?;
    let claim = fixture
        .spaces
        .claims
        .try_take(Wanted::exclusive(ClaimKind::Creation, [&workspace.id]))
        .await?
        .context("creation was unclaimed")?;
    let rules = RemovalRules {
        awaiting_setup: true,
        ..Default::default()
    };
    for state in [
        WorkspaceState::Ready,
        WorkspaceState::Failed,
        WorkspaceState::Preparing,
    ] {
        fixture.spaces.set_state(&workspace.id, state, None).await?;
        let refused = fixture
            .spaces
            .reserve_lifecycle_for_removal(&workspace.id, rules)
            .await;
        let error = refused
            .err()
            .context("a reservation passed the active creation")?
            .to_string();
        assert!(error.contains("being created"), "{error}");
        assert_eq!(
            fixture.spaces.workspace_by_id(&workspace.id).await?.state,
            state
        );
    }
    claim.release().await?;
    let reservation = fixture
        .spaces
        .reserve_lifecycle_for_removal(&workspace.id, rules)
        .await?;
    fixture.spaces.release_lifecycle(reservation, None).await?;
    fixture.store.shutdown().await;
    Ok(())
}
