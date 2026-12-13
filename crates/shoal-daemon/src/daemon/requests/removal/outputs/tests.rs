use super::*;
use crate::daemon::test_support::{manager, repository};
use shoal_daemon_base::callers::ScopedExecution;
use shoal_protocol::{
    cleanup::{OutputOutcome, OutputSkip},
    executions::ExecutionKind,
    test_support::execution,
};
use shoal_store::test_support::seeds;

#[tokio::test]
async fn only_the_calling_agent_is_exempt_from_the_execution_check() -> Result<()> {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    let ws = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await?;
    let selection = Selection {
        outputs: Pick::Only(vec![ws.id.to_string()]),
        ..Default::default()
    };
    let mut agent = execution("agent", ws.id.as_str());
    agent.agent = Some("codex".parse()?);
    let mut caller = Caller::of_space(ws.id.clone());
    caller.execution = Some(ScopedExecution {
        id: agent.id.clone(),
        kind: ExecutionKind::Command,
        agent_execution: None,
    });
    manager
        .store
        .write(move |tx| seeds::execution(tx, &agent))
        .await?;
    let preview = cleanup(&manager, Caller::root(), true, &selection).await?;
    assert!(
        matches!(&preview.outputs[0].outcome,OutputOutcome::Skipped(OutputSkip::Execution(name)) if name.contains("codex")),
        "{preview:?}"
    );
    let own = cleanup(&manager, &caller, true, &selection).await?;
    assert!(
        matches!(
            own.outputs[0].outcome,
            OutputOutcome::Skipped(OutputSkip::NoSnapshot)
        ),
        "{own:?}"
    );
    let build = execution("build", ws.id.as_str());
    manager
        .store
        .write(move |tx| seeds::execution(tx, &build))
        .await?;
    let busy = cleanup(&manager, &caller, false, &selection).await?;
    assert!(
        matches!(&busy.outputs[0].outcome,OutputOutcome::Skipped(OutputSkip::Execution(name)) if name.contains("build")),
        "{busy:?}"
    );
    Ok(())
}
