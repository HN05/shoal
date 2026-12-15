use super::*;
use crate::ci::run_action::tests::{forgejo_run, posts};
use shoal_forge_types::items::link::LinkKind;

#[tokio::test]
async fn a_stopped_job_reruns_alone_once_its_run_finished() -> Result<()> {
    use crate::test_support::{agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    let rerun = |server: &crate::test_support::Server, id: u64| {
        let forgejo = repo_on(server, ForgeKind::Forgejo, "team/repo");
        let url = ItemRef::numbered(&forgejo, LinkKind::Ci, 12).unwrap();
        let account = agent_on(server, "agent");
        async move { forgejo.rerun_job(&account, &url, JobId::new(id)).await }
    };
    let jobs = vec![
        ("build", "failure"),
        ("test", "failure"),
        ("lint", "success"),
    ];

    let running = forgejo_run("running", jobs.clone());
    assert_eq!(rerun(&running, 2).await?, JobRerun::Unfinished);
    assert!(posts(&running).is_empty());

    let finished = forgejo_run("failure", jobs);
    assert_eq!(rerun(&finished, 2).await?, JobRerun::Rerun);
    assert_eq!(
        posts(&finished),
        ["POST /api/v1/repos/team/repo/actions/jobs/2/rerun"]
    );
    assert_eq!(rerun(&finished, 3).await?, JobRerun::Settled);
    assert_eq!(rerun(&finished, 9).await?, JobRerun::Settled);
    assert_eq!(posts(&finished).len(), 1);
    Ok(())
}
