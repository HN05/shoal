use super::*;

#[test]
fn a_run_action_names_the_jobs_it_reran_one_by_one() {
    let acted = |action, jobs: &[&str]| RunActed {
        url: "https://forge/runs/12".into(),
        action,
        jobs: jobs.iter().map(|job| (*job).into()).collect(),
    };
    let text = run_acted_text(&acted(CiAction::Rerun, &["rust", "gate"]));
    assert!(
        text.contains("rust, gate") && text.ends_with("https://forge/runs/12"),
        "{text}"
    );
    let text = run_acted_text(&acted(CiAction::Cancel, &[]));
    assert!(text.ends_with(": https://forge/runs/12"), "{text}");
}
