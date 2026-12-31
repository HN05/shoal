use super::*;

use crate::config::{Config, Effective, repo::ConfigLayers};

fn settings(repository: &str) -> Effective {
    let layers = ConfigLayers {
        worktree_file: crate::config::repo::parse(repository).unwrap(),
        ..Default::default()
    };
    Config::default().resolve(&layers).unwrap()
}

fn issue() -> Subject {
    Subject {
        text: "i7: Decide {path}\nhttps://forge.example/r/issues/7\n".into(),
        prompt: None,
        issue: Some(IssueFields {
            number: 7,
            title: "Decide {path}".into(),
            url: "https://forge.example/r/issues/7".into(),
        }),
    }
}

fn worker(delivery: Delivery) -> Place<'static> {
    let space = Box::leak(Box::new(workspace().into()));
    in_repository(space, delivery)
}

#[test]
fn the_facts_tell_each_launch_how_it_receives_updates() {
    let settings = settings("");
    let checkout = in_checkout();
    for delivery in [Delivery::Pushed, Delivery::Prompted, Delivery::Watched] {
        let workspace = brief(&settings, &"worker".into(), worker(delivery), None).unwrap();
        let chat = brief(
            &settings,
            &"chat".into(),
            in_repository(&checkout, delivery),
            None,
        );
        for system in [workspace.system, chat.unwrap().system] {
            let watches = system.contains("`shoal watch pr`");
            assert_eq!(watches, delivery == Delivery::Watched, "{system}");
            assert!(!system.contains("{updates}"), "{system}");
        }
    }
}

#[test]
fn rules_follow_the_guidance_and_instructions_follow_the_subject() {
    let plain = settings("");
    let place = worker(Delivery::Watched);
    let guidance = brief(&plain, &"worker".into(), place, None).unwrap();
    assert!(
        guidance
            .system
            .starts_with("You are working in Shoal workspace topic")
    );
    assert_eq!(guidance.first_message, None);
    let started = brief(&plain, &"worker".into(), place, Some(&issue())).unwrap();
    assert_eq!(started.system, guidance.system);
    let instructions = plain.modes["worker"].instructions.trim_end();
    let subject = issue().text.trim_end().to_owned();
    assert_eq!(
        started.first_message,
        Some(format!("{subject}\n\n{instructions}"))
    );
    let added = settings(
        "[rules.worker]\ntext = 'Babysit {branch}.'\n\
         [modes.worker]\ninstructions = 'Then tell #{issue.number}.'\n",
    );
    let started = brief(&added, &"worker".into(), place, Some(&issue())).unwrap();
    assert_eq!(
        started.system,
        format!("{}\n\nBabysit topic.", guidance.system)
    );
    assert_eq!(
        started.first_message,
        Some(format!("{subject}\n\n{instructions}\n\nThen tell #7."))
    );
    let error = brief(&plain, &"triage".into(), place, None).unwrap_err();
    assert!(error.to_string().contains("no mode triage"), "{error}");
}

#[test]
fn a_prompt_stays_literal_between_the_issue_and_rendered_instructions() {
    let settings = settings("[modes.triage]\ninstructions = 'Label #{issue.number}.'");
    let prompt = "Check {issue.title}.\n  Keep this line.  \n";
    let subject = Subject::for_start(Some(issue()), Some(prompt.into()));
    let brief = brief(
        &settings,
        &"triage".into(),
        worker(Delivery::Watched),
        subject.as_ref(),
    )
    .unwrap();
    assert_eq!(
        brief.first_message,
        Some(format!(
            "{}\n\n{prompt}\n\nLabel #7.",
            issue().text.trim_end()
        ))
    );
}

fn assert_layers(system: &str, place_text: &str, rules: &str) {
    let at = |text: &str| {
        system
            .find(text)
            .unwrap_or_else(|| panic!("no {text}: {system}"))
    };
    assert!(at(place_text) < at("`shoal done`"), "{system}");
    assert!(at(place_text) < at("`shoal set --name`"), "{system}");
    assert!(system.ends_with(rules), "{system}");
    assert!(!system.contains('{'), "{system}");
}

fn in_repository(space: &Space, delivery: Delivery) -> Place<'_> {
    Place {
        space,
        repo: Some("shoal"),
        delivery,
    }
}

fn without_worktree(workdir: Workdir) -> Space {
    let mut space: Space = workspace().into();
    let id = space.repository_id().unwrap().clone();
    space.repository = match workdir {
        Workdir::RootDir { .. } => None,
        _ => Some(crate::model::SpaceRepository::without_worktree(id)),
    };
    space.workdir = workdir;
    space
}

fn in_checkout() -> Space {
    without_worktree(Workdir::Checkout {
        path: "/repo".into(),
    })
}

fn in_root_dir() -> Space {
    without_worktree(Workdir::RootDir {
        path: "/home/me/shoal".into(),
    })
}

#[test]
fn every_space_gets_its_facts_and_the_space_rules_before_its_modes_rules() {
    let settings = settings(
        "[rules.worker]\ntext = 'Babysit {branch} of {repo}.'\n\
         [rules.chat]\ntext = 'Answer in {repo}.'\n",
    );
    let worker = brief(&settings, &"worker".into(), worker(Delivery::Pushed), None).unwrap();
    assert_layers(
        &worker.system,
        "workspace topic",
        "\n\nBabysit topic of shoal.",
    );
    let checkout = in_checkout();
    for (space, place_text) in [(&checkout, "checkout at /repo")] {
        let place = in_repository(space, Delivery::Pushed);
        let chat = brief(&settings, &"chat".into(), place, None).unwrap();
        assert_layers(&chat.system, place_text, "\n\nAnswer in shoal.");
        for (mode, instructions) in [
            ("plan", include_str!("../modes/plan.md")),
            ("coordinate", include_str!("../modes/coordinate.md")),
        ] {
            let issue_chat = brief(&settings, &mode.into(), place, Some(&issue())).unwrap();
            assert_eq!(issue_chat.system, chat.system, "{mode}");
            let first = issue_chat.first_message.unwrap();
            assert!(first.starts_with("i7: Decide {path}\n"), "{first}");
            assert!(first.ends_with(last_line(instructions)), "{first}");
        }
    }
}

#[test]
fn an_agent_whose_mode_works_in_a_worktree_is_told_to_add_one_only_without_one() {
    let settings = settings("[modes.start]\nworktree = true\n");
    let checkout = in_checkout();
    let checkout = in_repository(&checkout, Delivery::Pushed);
    let told = |mode: &str, place| {
        let brief = brief(&settings, &mode.into(), place, Some(&issue())).unwrap();
        assert!(!brief.system.contains('{'), "{}", brief.system);
        brief.system.contains("shoal worktree add <branch>")
    };
    for mode in ["worker", "start"] {
        assert!(told(mode, checkout), "{mode}");
        assert!(!told(mode, worker(Delivery::Pushed)), "{mode}");
    }
    assert!(!told("chat", checkout));
}

fn last_line(instructions: &str) -> &str {
    instructions.trim_end().lines().last().unwrap()
}

#[test]
fn a_reader_is_told_each_worktree_it_reads_last() {
    let settings = settings("[rules.chat]\ntext = 'Answer in {repo}.'\n");
    let mut reader = in_checkout();
    reader.accesses = serde_json::from_value(serde_json::json!([
        {
            "worktree": {"id": "w", "number": 3, "path": "/work/{fix}"},
            "access": "read",
            "writers": [{"id": "s", "number": 12, "name": "fix"}],
        },
        {"worktree": {"id": "own", "number": 4, "path": "/work/own"}, "access": "write"},
    ]))
    .unwrap();
    let place = in_repository(&reader, Delivery::Pushed);
    let system = brief(&settings, &"chat".into(), place, None)
        .unwrap()
        .system;
    assert!(!system.contains("/work/own"), "{system}");
    let read = "- worktree 3 at /work/{fix}, of s12 fix";
    assert!(system.contains(read), "{system}");
    assert!(
        system.find("Answer in shoal.") < system.find(read),
        "{system}"
    );
    let unread = in_checkout();
    let unread = in_repository(&unread, Delivery::Pushed);
    let system = brief(&settings, &"chat".into(), unread, None)
        .unwrap()
        .system;
    assert!(!system.contains("reads the worktrees"), "{system}");
}

#[test]
fn a_space_that_reads_only_its_own_worktree_is_told_of_no_reads() {
    let settings = settings("");
    let mut workspace = workspace();
    workspace.accesses = serde_json::from_value(serde_json::json!([
        {"worktree": {"id": "id", "number": 1, "path": "/work/topic"}, "access": "read",
            "hold": {}},
    ]))
    .unwrap();
    let space = Space::from(workspace);
    let place = in_repository(&space, Delivery::Pushed);
    let system = brief(&settings, &"review".into(), place, None)
        .unwrap()
        .system;
    assert!(!system.contains("reads the worktrees"), "{system}");
}

#[test]
fn the_agent_of_a_workspace_at_a_commit_is_told_how_to_give_it_a_branch() {
    let settings = settings("[rules.worker]\ntext = 'Check out {head}.'\n");
    let mut workspace = workspace();
    workspace.head = crate::model::Head::Commit(crate::model::StartingCommit {
        commit: "3f2a9c1".repeat(6).into(),
        made_for: Some(crate::model::MadeFor::Pr(
            crate::forge::numbers::PullNumber::new(8),
        )),
    });
    let space = Space::from(workspace);
    let place = in_repository(&space, Delivery::Pushed);
    let system = brief(&settings, &"worker".into(), place, None)
        .unwrap()
        .system;
    let opening = "workspace topic at commit 3f2a9c1 (pr8) at /work/topic.";
    assert!(system.contains(opening), "{system}");
    for path in ["`pr-8`", "shoal branch create <name>", "builds on pr8"] {
        assert!(system.contains(path), "{system}");
    }
    assert!(
        system.contains("Check out at commit 3f2a9c1 (pr8)."),
        "{system}"
    );
}

#[test]
fn built_in_modes_carry_the_work_rule_until_a_mode_leaves_it_out() {
    let place = worker(Delivery::Watched);
    let system = |config: &str| {
        brief(&settings(config), &"worker".into(), place, None)
            .unwrap()
            .system
    };
    let extended = system("[rules.work]\ntext = 'Push often.'\n");
    assert!(extended.contains("`shoal resolve`"), "{extended}");
    assert!(extended.ends_with("Push often."), "{extended}");
    let left_out = system("[modes.worker]\nrules = ['worker']\n");
    assert!(!left_out.contains("`shoal resolve`"), "{left_out}");
}

#[test]
fn a_repository_extends_each_built_in_mode_through_a_rule_of_its_name() {
    let checkout = in_checkout();
    let root_dir = in_root_dir();
    let root = Place {
        space: &root_dir,
        repo: None,
        delivery: Delivery::Pushed,
    };
    for (name, mode) in modes::built_in_modes() {
        let place = match (mode.worktree, mode.repository) {
            (Some(worktree), _) if worktree.works_in_one() => worker(Delivery::Pushed),
            (_, Some(false)) => root,
            _ => in_repository(&checkout, Delivery::Pushed),
        };
        let added = format!("Only for {name}.");
        let settings = settings(&format!("[rules.{name}]\ntext = '{added}'\n"));
        let system = brief(&settings, &name.as_str().into(), place, None)
            .unwrap()
            .system;
        assert!(system.ends_with(&added), "{name}: {system}");
    }
}

#[test]
fn a_chat_mode_without_the_chat_rule_still_gets_the_facts_and_space_rules() {
    let settings = settings(
        "[rules.triage]\ntext = 'Label it.'\n\
         [modes.triage]\nworktree = false\nrules = ['triage']\n",
    );
    let checkout = in_checkout();
    let place = in_repository(&checkout, Delivery::Pushed);
    let triage = brief(&settings, &"triage".into(), place, None).unwrap();
    assert_layers(&triage.system, "checkout at /repo", "\n\nLabel it.");
}

#[test]
fn a_chat_without_a_repository_is_told_it_runs_in_root_dir() {
    let root_dir = in_root_dir();
    let place = Place {
        space: &root_dir,
        repo: None,
        delivery: Delivery::Pushed,
    };
    let chat = brief(&settings(""), &"chat".into(), place, None).unwrap();
    assert!(
        chat.system.contains("directory at /home/me/shoal"),
        "{}",
        chat.system
    );
}

#[test]
fn plan_instructions_swap_only_configured_labels() {
    let place = worker(Delivery::Watched);
    let first = |config: &str| {
        brief(&settings(config), &"plan".into(), place, Some(&issue()))
            .unwrap()
            .first_message
            .unwrap()
    };
    let labelled = "[modes.plan]\nlabel = 'needs-plan'\n[modes.worker]\nlabel = 'planned'\n\
                    [modes.coordinate]\nlabel = 'split'\n";
    let swap = first(labelled);
    assert!(swap.contains("replace its `needs-plan` label"), "{swap}");
    assert!(
        swap.contains("`split` for `coordinate`, `planned` for `worker`."),
        "{swap}"
    );
    let alone = first("[modes.plan]\nlabel = 'needs-plan'\n");
    assert!(alone.contains("remove its `needs-plan` label"), "{alone}");
    let add = first("[modes.worker]\nlabel = 'planned'\n");
    assert!(
        add.contains("add the label") && add.contains("`planned` for `worker`."),
        "{add}"
    );
    let text = first("");
    assert!(!text.contains("label"), "{text}");
}

#[test]
fn a_copy_of_the_guidance_opening_repeats_it() {
    let earlier_default = "You are working in Shoal workspace {worktree} on branch {branch} at {path}.\n\
             Follow the repository's instructions.";
    assert!(repeats_guidance(earlier_default));
    assert!(!repeats_guidance("Babysit {branch}."));
}

fn workspace() -> crate::model::Workspace {
    serde_json::from_value(serde_json::json!({
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "started_at": 0, "worktree_id": "id", "workdir": {"kind": "worktree", "path": "/work/topic", "id": "id", "branch": "topic"},
        "id": "id", "repository_id": "repo", "name": "topic", "branch": "topic",
        "path": "/work/topic", "state": "ready", "created_at": 0, "updated_at": 0,
        "checkout": {"state": "created", "base": {"commit": "abc"}, "git_dir": "/admin"},
    }))
    .unwrap()
}

#[test]
fn restored_rules_name_the_issue_the_space_links() {
    let settings =
        settings("[rules.worker]\ntext = 'On #{issue.number}, {issue.title}: {issue.url}'\n");
    let mut linked = workspace();
    let url = "https://forge.example/team/repo/issues/7";
    linked.links.issues = vec![crate::model::LinkedItem {
        url: url.parse().unwrap(),
        title: Some("Decide".into()),
    }];
    let issue = IssueFields::linked(&linked.links);
    let space = Space::from(linked.clone());
    let place = in_repository(&space, Delivery::Watched);
    let system = system(&settings, &"worker".into(), place, issue.as_ref()).unwrap();
    assert_layers(
        &system,
        "workspace topic",
        &format!("\n\nOn #7, Decide: {url}"),
    );
    linked.links.issues.clear();
    assert!(IssueFields::linked(&linked.links).is_none());
}

#[test]
fn a_workspace_agent_is_told_to_run_the_configured_commands_through_shoal() {
    let configured = settings("[commands]\ntest = ['cargo', 'test']\nlint = ['cargo', 'clippy']\n");
    let system = brief(
        &configured,
        &"worker".into(),
        worker(Delivery::Pushed),
        None,
    )
    .unwrap()
    .system;
    assert!(system.contains("`shoal run <name>`"), "{system}");
    assert!(
        system.contains("This repository's commands: `lint`, `test`."),
        "{system}"
    );
    let plain = brief(
        &settings(""),
        &"worker".into(),
        worker(Delivery::Pushed),
        None,
    );
    let system = plain.unwrap().system;
    assert!(system.contains("`shoal run <name>`"), "{system}");
    assert!(!system.contains("This repository's commands"), "{system}");
    let checkout = in_checkout();
    let chat = brief(
        &configured,
        &"chat".into(),
        in_repository(&checkout, Delivery::Pushed),
        None,
    );
    let system = chat.unwrap().system;
    assert!(!system.contains("shoal run"), "{system}");
}
