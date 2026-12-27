use super::*;
use shoal_forge_types::{
    ci::{JobState, job_failure::FailedTests},
    numbers::JobId,
};

#[test]
fn logs_come_from_the_failed_job_a_check_links_where_the_forge_serves_them() {
    let github = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    let job = "https://github.com/team/repo/actions/runs/12/job/34";
    let check = |name: &str, state, target: &str| (name.into(), state, target.into());
    let checks = [
        check("rust", JobState::Finished, job),
        check("rust", JobState::Failed, job),
        check("docs", JobState::Running, job),
        check("coverage", JobState::Failed, "https://coverage.example/7"),
    ];
    let (_, location, target) = github.failed_job(&checks, "rust").unwrap();
    assert_eq!(target, job);
    assert_eq!(
        github.kind().job_log_endpoint(location).unwrap(),
        "actions/jobs/34/logs"
    );
    assert!(github.failed_job(&checks, "docs").is_err());
    assert!(github.failed_job(&checks, "lint").is_err());
    let error = github.failed_job(&checks, "coverage").unwrap_err();
    assert!(error.downcast_ref::<NoJobLog>().is_some(), "{error}");

    let gitlab = ForgeRepo::parse("https://gitlab.com/group/repo").unwrap();
    let location = Location::GitLab {
        job: JobId::new(56),
    };
    assert_eq!(
        gitlab.kind().job_log_endpoint(location).unwrap(),
        "jobs/56/trace"
    );
    let bitbucket = ForgeRepo::parse("https://bitbucket.org/team/repo").unwrap();
    let error = bitbucket.kind().job_log_endpoint(location).unwrap_err();
    assert!(
        error
            .downcast_ref::<shoal_forge_types::capability::Unsupported>()
            .is_some(),
        "{error}"
    );
}

#[test]
fn a_failed_check_update_names_the_failure_or_why_its_log_is_unavailable() {
    let log = |failure| Ok(CheckLog::from_text("pr", "rust", "", failure));
    let cut_off = JobFailure {
        step: Some("Test".into()),
        ending: Some(JobEnding::CutOff),
        failed_tests: FailedTests {
            names: (1..=6).map(|test| format!("test {test}")).collect(),
            unlisted: 0,
        },
    };
    let summary = failed_log_summary(log(cut_off)).unwrap();
    assert!(
        summary.starts_with("; failed step: Test; the log stops mid-step")
            && summary.ends_with("; failed tests: test 1, test 2, test 3, test 4, test 5, 1 more"),
        "{summary}"
    );
    assert_eq!(
        failed_log_summary(log(JobFailure::default())).as_deref(),
        Some("")
    );
    let external = anyhow::Error::new(NoJobLog {
        name: "coverage".into(),
    });
    assert_eq!(failed_log_summary(Err(external)), None);
    let summary = failed_log_summary(Err(anyhow::anyhow!("{}", "x".repeat(1000)))).unwrap();
    assert!(summary.contains(&"x".repeat(MAX_LOG_ERROR)), "{summary}");
    assert!(
        !summary.contains(&"x".repeat(MAX_LOG_ERROR + 1)),
        "{summary}"
    );
}

#[tokio::test]
async fn failed_logs_leave_out_another_repositorys_prs() {
    let forge = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    let view = serde_json::json!({
        "url": "https://github.com/them/tool/pull/7", "kind": "pr",
        "number": 7, "title": "Fix", "state": "open", "author": "them",
        "created_at": "", "labels": [], "body": "",
        "pr": {"head": "fix", "base": "main", "draft": false, "merge_conflicts": null,
            "checks": [{"name": "rust", "result": "failure"}], "review": null},
    });
    let mut views = [serde_json::from_value::<ItemView>(view).unwrap()];
    let account = crate::transport::account::Account::default();
    forge.read_failed_logs(&account, &mut views).await;
    assert!(views[0].errors.is_empty(), "{:?}", views[0].errors);
    assert!(views[0].check_logs.is_empty());
}
