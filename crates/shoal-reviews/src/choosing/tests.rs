use super::*;
use shoal_protocol::agent::ModelChoice;

const REVIEWERS: &str = "[agents.present]\ncommand = ['sh']\nreview = ['{prompt}']\n\
     [agents.absent]\ncommand = ['no-such-reviewer']\nreview = ['{prompt}']\n";

fn settings(text: &str) -> Effective {
    let config = crate::config::Config::from_toml(text).unwrap();
    config.resolve(&Default::default()).unwrap()
}

fn request(reviewer: ReviewerAsk, post: Option<bool>) -> ReviewerRequest {
    ReviewerRequest {
        reviewer,
        model: ModelChoice::default(),
        post,
        pull: false,
        search_path: "/usr/bin:/bin".into(),
    }
}

fn agent(name: &str) -> Option<Agent> {
    Some(name.into())
}

/// Every agent program of `settings`, as a caller's search path that has
/// them all.
fn every_program(settings: &Effective) -> BTreeSet<String> {
    (settings.launchers.values())
        .filter_map(|argv| argv.first().cloned())
        .collect()
}

fn present() -> BTreeSet<String> {
    BTreeSet::from(["sh".to_owned()])
}

#[test]
fn the_search_path_holds_only_the_programs_it_has() {
    let settings = settings(REVIEWERS);
    let installed = installed_programs(&settings, OsStr::new("/usr/bin:/bin"));
    assert!(installed.contains("sh"), "{installed:?}");
    assert!(!installed.contains("no-such-reviewer"), "{installed:?}");
}

#[test]
fn a_reviewer_needs_only_its_review_command_installed() {
    let settings = settings(REVIEWERS);
    reviewer_available(&settings, &"present".into(), &present()).unwrap();
    let refused = reviewer_available(&settings, &"absent".into(), &present()).unwrap_err();
    assert!(
        refused.to_string().contains("no-such-reviewer"),
        "{refused}"
    );
    assert!(reviewer_available(&settings, &"unknown".into(), &present()).is_err());
}

#[test]
fn a_manual_command_leaves_the_choice_to_the_caller() {
    let settings = settings("[commands]\nreview = ['true']\n[review]\nagent = 'codex'\n");
    let every = every_program(&settings);
    let settled = settled_reviewer(&settings, &request(ReviewerAsk::Ask, None), &every).unwrap();
    assert_eq!(
        settled,
        SettledReviewer::Choice {
            configured: agent("codex")
        }
    );
    let manual = settled_reviewer(&settings, &request(ReviewerAsk::Manual, None), &every);
    assert_eq!(manual.unwrap(), SettledReviewer::Manual);
}

#[test]
fn choosing_whether_to_post_chooses_the_configured_agent() {
    let settings = settings("[commands]\nreview = ['true']\n[review]\nagent = 'codex'\n");
    let settled = settled_reviewer(
        &settings,
        &request(ReviewerAsk::Ask, Some(true)),
        &every_program(&settings),
    );
    assert_eq!(
        settled.unwrap(),
        SettledReviewer::Agent {
            agent: "codex".into(),
            post: true
        }
    );
}

#[test]
fn without_a_manual_command_the_review_post_setting_decides() {
    let settings = settings("[review]\nagent = 'codex'\npost = true\n");
    let settled = settled_reviewer(
        &settings,
        &request(ReviewerAsk::Ask, None),
        &every_program(&settings),
    );
    assert_eq!(
        settled.unwrap(),
        SettledReviewer::Agent {
            agent: "codex".into(),
            post: true
        }
    );
}

#[test]
fn without_a_configured_agent_the_caller_picks_among_those_that_can_review() {
    let settings = settings(REVIEWERS);
    let ask = request(ReviewerAsk::Agent { agent: None }, None);
    let settled = settled_reviewer(&settings, &ask, &present()).unwrap();
    assert_eq!(
        settled,
        SettledReviewer::PickAgent {
            options: vec!["present".into()]
        }
    );
}

#[test]
fn an_agent_that_cannot_review_is_refused() {
    let settings = settings(REVIEWERS);
    let ask = request(
        ReviewerAsk::Agent {
            agent: agent("absent"),
        },
        None,
    );
    let refused = settled_reviewer(&settings, &ask, &present()).unwrap_err();
    assert!(
        refused.to_string().contains("no-such-reviewer"),
        "{refused}"
    );
}
