use super::*;
use crate::model::Head;
use crate::stand_in::{Fixture, repository};
use crate::state::WorkspaceState;
use shoal_protocol::space_names::SpaceName;

#[tokio::test]
async fn insertion_records_an_immediate_attempt_with_its_claim() -> Result<()> {
    let fixture = Fixture::new().await;
    let path = repository(fixture.root.path(), "repo");
    let repo = fixture
        .register_repository(path.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = Workspace::new_record(
        repo.id.clone(),
        SpaceName::derive("topic", "workspace"),
        repo.workspaces_dir.join("topic"),
        Head::Branch("topic".into()),
        WorkspaceState::Preparing,
    );
    let id = workspace.id.clone();
    let recorded = fixture
        .spaces
        .insert_placed(
            &*fixture,
            workspace,
            None,
            Placement::Below(tree::Parent::root(), crate::model::Access::Write),
            (
                WorktreePlan::Create(PendingWorktree::of(
                    (
                        super::super::WorkspaceSource::New { base: None },
                        None,
                        None,
                    ),
                    None,
                    (None, crate::config::modes::BuildOutputs::Seeded),
                )),
                true,
            ),
        )
        .await?;
    let visible = fixture.spaces.workspace_by_id(&id).await?;
    assert_eq!(visible.state, WorkspaceState::Preparing);
    let snapshot = fixture.store.state();
    assert!(super::super::awaits_seeded_worktree(&snapshot, &id)?);
    assert!(shoal_daemon_base::claims::records::held(
        &snapshot,
        ClaimKind::Creation,
        visible.repository.worktree.id.as_str()
    ));
    let claim = recorded
        .creation
        .context("immediate insertion claims creation")?;
    claim.release().await?;
    fixture.store.shutdown().await;
    Ok(())
}
