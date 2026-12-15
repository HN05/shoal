use super::*;
use crate::daemon::test_support::{manager, seeds::output_seed};
use shoal_protocol::{
    cleanup::{OutputOutcome, OutputSkip},
    executions::ExecutionKind,
    model::Access,
    space_names::SpaceSelector,
    test_support::execution,
};
use shoal_store::test_support::seeds;

#[tokio::test]
async fn a_terminal_and_agent_leave_outputs_eligible_but_a_shared_run_blocks_them() -> Result<()> {
    use std::{fs, process::Stdio};
    let (temp, manager) = manager().await;
    let repo = output_seed(&manager, temp.path()).await;
    let ws = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await?;
    let mut other = ws.clone();
    other.id = "other".into();
    other.name = "other".into();
    other.accesses.clear();
    let selection = Selection {
        outputs: Pick::Only(vec![ws.id.to_string()]),
        ..Default::default()
    };
    let mut agent = execution("agent", ws.id.as_str());
    agent.agent = Some("codex".parse()?);
    let tree = ws.repository.worktree.id.clone();
    let writer = other.id.clone();
    manager
        .store
        .write(move |tx| {
            seeds::worker(tx, &other)?;
            shoal_spaces::accesses::records::grant(tx, &other.id, &tree, Access::Write, false);
            seeds::execution(tx, &agent)
        })
        .await?;
    let mut terminal = tokio::process::Command::new("sh")
        .args(["-c", "sh -c 'cat; :' ; :"])
        .current_dir(&ws.path)
        .stdin(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let source = ws.path.join("seed.sh");
    fs::write(&source, "edited")?;
    let extra = ws.path.join("out/extra");
    fs::write(&extra, "discard")?;
    let preview = cleanup(&manager, Caller::root(), true, &selection).await?;
    assert!(
        matches!(preview.outputs[0].outcome, OutputOutcome::Reset { .. }),
        "{preview:?}"
    );
    let run = manager
        .agents
        .begin_execution_placed(
            &*manager,
            &SpaceSelector::id(&writer),
            None,
            ExecutionKind::Command,
            Caller::root(),
            shoal_agents::executions::ExecutionRequest {
                shoal_run: true,
                ..Default::default()
            },
        )
        .await?;
    for dry_run in [true, false] {
        let busy = cleanup(&manager, Caller::root(), dry_run, &selection).await?;
        assert!(
            matches!(&busy.outputs[0].outcome, OutputOutcome::Skipped(OutputSkip::Execution(name)) if name.contains(run.plan.id.as_str())),
            "{busy:?}"
        );
    }
    assert!(extra.exists(), "{}", extra.display());
    manager
        .agents
        .finish_execution(&*manager, run.plan.id, ExecutionKind::Command, Some(0))
        .await?;
    let reset = cleanup(&manager, Caller::root(), false, &selection).await?;
    assert!(
        matches!(reset.outputs[0].outcome, OutputOutcome::Reset { .. }),
        "{reset:?}"
    );
    assert!(!extra.exists(), "{}", extra.display());
    assert_eq!(fs::read_to_string(source)?, "edited");
    assert!(terminal.try_wait()?.is_none());
    drop(terminal.stdin.take());
    terminal.wait().await?;
    Ok(())
}
