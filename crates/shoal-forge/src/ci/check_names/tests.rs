use super::*;
use shoal_forge_types::backends::{forgejo::Forgejo, github::GitHub};

const RUST: &str = "ci / rust (fmt, clippy, test, scripts) (pull_request)";

fn select<'a>(backend: &impl Checks, names: &[&'a str], wanted: &str) -> Result<&'a str> {
    select_check(backend, names.iter().copied(), wanted)
}

#[test]
fn a_forgejo_check_goes_by_its_job_name_with_or_without_workflow_and_event() {
    let names = [RUST, "ci / gate (pull_request)", RUST];
    for wanted in [
        RUST,
        "ci / rust (fmt, clippy, test, scripts)",
        "rust (fmt, clippy, test, scripts) (pull_request)",
        "rust (fmt, clippy, test, scripts)",
    ] {
        assert_eq!(select(&Forgejo, &names, wanted).unwrap(), RUST, "{wanted}");
    }
    // A part of a job's name selects nothing.
    assert!(select(&Forgejo, &names, "rust").is_err());
}

#[test]
fn an_exact_name_wins_over_a_check_it_is_a_short_form_of() {
    let names = ["ci / docs (push)", "docs"];
    assert_eq!(select(&Forgejo, &names, "docs").unwrap(), "docs");
}

#[test]
fn a_short_name_of_several_checks_is_refused_with_their_full_names() {
    let names = [
        "ci / rust (pull_request)",
        "ci / rust (push)",
        "ci / docs (push)",
    ];
    let error = select(&Forgejo, &names, "ci / rust")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("several")
            && error.contains("ci / rust (pull_request), ci / rust (push)")
            && !error.contains("docs"),
        "{error}"
    );
}

#[test]
fn an_unknown_name_is_refused_with_the_heads_checks() {
    let names = [RUST, "ci / gate (pull_request)", RUST];
    let error = select(&Forgejo, &names, "lint").unwrap_err().to_string();
    assert!(
        error.contains(&format!("{RUST}, ci / gate (pull_request)")),
        "{error}"
    );
    let error = select(&Forgejo, &[], "lint").unwrap_err().to_string();
    assert!(error.contains("no checks"), "{error}");
}

#[test]
fn a_forge_without_decorations_matches_only_full_names() {
    let names = ["ci / rust (push)"];
    assert!(select(&GitHub, &names, "rust").is_err());
    assert!(select(&GitHub, &names, "ci / rust").is_err());
}
