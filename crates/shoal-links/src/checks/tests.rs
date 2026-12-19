use shoal_forge_types::ci::{
    checks::{CheckLog, JOB_URL_BYTES, TAIL_BYTES},
    job_failure::{FailedTests, JobEnding, JobFailure, LISTED_TESTS, TEST_NAME_BYTES},
};
use shoal_protocol::protocol::MAX_FRAME;

#[test]
fn the_longest_log_tail_fits_one_protocol_frame_even_when_escaped() {
    let log = CheckLog {
        url: "pr".into(),
        name: "rust".into(),
        job_url: Some("\0".repeat(JOB_URL_BYTES)),
        text: "\0".repeat(TAIL_BYTES),
        truncated: true,
        failure: JobFailure {
            step: Some("\0".repeat(256)),
            ending: Some(JobEnding::CutOff),
            failed_tests: FailedTests {
                names: vec!["\0".repeat(TEST_NAME_BYTES); LISTED_TESTS],
                unlisted: usize::MAX,
            },
        },
    };
    assert!(serde_json::to_vec(&log).unwrap().len() < MAX_FRAME);
}

#[tokio::test]
async fn related_prs_do_not_supply_or_obscure_the_default_check_log_pr() {
    use shoal_forge_types::{ForgeRepo, items::link::Selection};
    use shoal_protocol::model::{LinkedItem, Relation};

    let mut fixture = crate::stand_in::fixture::Fixture::new("").await;
    let space = crate::space::LinkSpace::from(fixture.workspace("worker", "fix").await);
    let forge = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    let related = LinkedItem {
        url: "https://github.com/team/repo/pull/1".parse().unwrap(),
        title: None,
    };
    fixture
        .links
        .record_items(&space.id, vec![(Relation::Related, related)])
        .await
        .unwrap();
    let selection = Selection::default();
    let selected = || fixture.links.check_log_pr(Some(&space), &forge, &selection);
    assert!(selected().await.is_err());
    let assigned = "https://github.com/team/repo/pull/2";
    fixture.watch(&space.id, assigned).await;
    assert_eq!(selected().await.unwrap().url(), assigned);
}
