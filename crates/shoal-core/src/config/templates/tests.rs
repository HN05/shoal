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
        text: "Issue #7: Decide {path}\nhttps://forge.example/r/issues/7\n".into(),
        issue: Some(IssueFields {
            number: 7,
            title: "Decide {path}".into(),
            url: "https://forge.example/r/issues/7".into(),
        }),
    }
}

fn worker(delivery: Delivery) -> Place<'static> {
    let workspace = Box::leak(Box::new(workspace()));
    Place::Workspace {
        workspace,
        delivery,
    }
}

#[test]
fn the_facts_tell_each_launch_how_it_receives_updates() {
    let settings = settings("");
    let repo = repository();
    for delivery in [Delivery::Pushed, Delivery::Watched] {
        let workspace = brief(&settings, &"worker".into(), worker(delivery), None).unwrap();
        let chat = brief(
            &settings,
            &"chat".into(),
            chat(ChatHome::Checkout(&repo), delivery),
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
    // The subject is never rendered; the instructions are.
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

/// Asserts that `system` holds the facts that name `place_text`, then both
/// space rules, then `rules`, the mode's rules, with every field filled in.
fn assert_layers(system: &str, place_text: &str, rules: &str) {
    let at = |text: &str| {
        system
            .find(text)
            .unwrap_or_else(|| panic!("no {text}: {system}"))
    };
    assert!(at(place_text) < at("`shoal done`"), "{system}");
    assert!(at(place_text) < at("`shoal rename`"), "{system}");
    assert!(system.ends_with(rules), "{system}");
    assert!(!system.contains('{'), "{system}");
}

fn repository() -> crate::model::Repository {
    serde_json::from_value(serde_json::json!({
        "id": "r", "path": "/repo", "source": "/repo", "number": 1, "last_used": 0,
        "workspaces_dir": "/shoal/repo",
    }))
    .unwrap()
}

fn chat(home: ChatHome<'_>, delivery: Delivery) -> Place<'_> {
    Place::Chat {
        repo: Some("shoal"),
        home,
        delivery,
        reads: &[],
    }
}

#[test]
fn every_space_gets_its_facts_and_the_space_rules_before_its_modes_rules() {
    let settings = settings(
        "[rules.worker]\ntext = 'Babysit {branch}.'\n\
         [rules.chat]\ntext = 'Answer in {repo}.'\n",
    );
    let worker = brief(&settings, &"worker".into(), worker(Delivery::Pushed), None).unwrap();
    assert_layers(&worker.system, "workspace topic", "\n\nBabysit topic.");
    let repo = repository();
    for (home, place_text) in [(ChatHome::Checkout(&repo), "checkout at /repo")] {
        let place = chat(home, Delivery::Pushed);
        let chat = brief(&settings, &"chat".into(), place, None).unwrap();
        assert_layers(&chat.system, place_text, "\n\nAnswer in shoal.");
        for (mode, instructions) in [
            ("plan", include_str!("../modes/plan.md")),
            ("coordinate", include_str!("../modes/coordinate.md")),
        ] {
            let issue_chat = brief(&settings, &mode.into(), place, Some(&issue())).unwrap();
            assert_eq!(issue_chat.system, chat.system, "{mode}");
            let first = issue_chat.first_message.unwrap();
            assert!(first.starts_with("Issue #7: Decide {path}\n"), "{first}");
            assert!(first.ends_with(last_line(instructions)), "{first}");
        }
    }
}

/// The last line of a mode's built-in `instructions`, which ends its first
/// message.
fn last_line(instructions: &str) -> &str {
    instructions.trim_end().lines().last().unwrap()
}

#[test]
fn a_reader_is_told_each_worktree_it_reads_last() {
    let settings = settings("[rules.chat]\ntext = 'Answer in {repo}.'\n");
    let repo = repository();
    let reads: Vec<crate::model::ReadWorktree> = serde_json::from_value(serde_json::json!([
        {"id": "w", "number": 12, "name": "fix", "path": "/work/{fix}"},
    ]))
    .unwrap();
    let place = Place::Chat {
        repo: Some("shoal"),
        home: ChatHome::Checkout(&repo),
        delivery: Delivery::Pushed,
        reads: &reads,
    };
    let system = brief(&settings, &"chat".into(), place, None)
        .unwrap()
        .system;
    // The path stays as it is, braces and all.
    let read = "- space 12 fix at /work/{fix}";
    assert!(system.contains(read), "{system}");
    assert!(
        system.find("Answer in shoal.") < system.find(read),
        "{system}"
    );
    let unread = chat(ChatHome::Checkout(&repo), Delivery::Pushed);
    let system = brief(&settings, &"chat".into(), unread, None)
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
    let place = Place::Workspace {
        workspace: &workspace,
        delivery: Delivery::Pushed,
    };
    let system = brief(&settings, &"worker".into(), place, None)
        .unwrap()
        .system;
    let opening = "workspace topic at commit 3f2a9c1 (PR #8) at /work/topic.";
    assert!(system.contains(opening), "{system}");
    // A fork's PR offers both its head and a PR of the workspace's own.
    for path in ["`pr-8`", "shoal branch create <name>", "builds on #8"] {
        assert!(system.contains(path), "{system}");
    }
    assert!(
        system.contains("Check out at commit 3f2a9c1 (PR #8)."),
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
    assert!(extended.contains("`shoal thread resolve`"), "{extended}");
    assert!(extended.ends_with("Push often."), "{extended}");
    let left_out = system("[modes.worker]\nrules = ['worker']\n");
    assert!(!left_out.contains("`shoal thread resolve`"), "{left_out}");
}

#[test]
fn a_repository_extends_each_built_in_mode_through_a_rule_of_its_name() {
    let repo = repository();
    let root = Place::Chat {
        repo: None,
        home: ChatHome::Root(std::path::Path::new("/home/me/shoal")),
        delivery: Delivery::Pushed,
        reads: &[],
    };
    for (name, mode) in modes::built_in_modes() {
        let place = match (mode.worktree, mode.repository) {
            (Some(true), _) => worker(Delivery::Pushed),
            (_, Some(false)) => root,
            _ => chat(ChatHome::Checkout(&repo), Delivery::Pushed),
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
    let repo = repository();
    let place = chat(ChatHome::Checkout(&repo), Delivery::Pushed);
    let triage = brief(&settings, &"triage".into(), place, None).unwrap();
    assert_layers(&triage.system, "checkout at /repo", "\n\nLabel it.");
}

#[test]
fn setup_takes_its_base_modes_rules_and_its_own_instructions() {
    let settings = settings(
        "[rules.worker]\ntext = 'Babysit {branch}.'\n\
         [rules.orchestrate]\ntext = 'Manage every space.'\n",
    );
    let subject = Subject::told("Write the config.".into());
    let root = Place::Chat {
        repo: None,
        home: ChatHome::Root(std::path::Path::new("/home/me/shoal")),
        delivery: Delivery::Pushed,
        reads: &[],
    };
    for (place, base) in [(worker(Delivery::Pushed), "worker"), (root, "orchestrate")] {
        let setup = brief(&settings, &modes::ModeName::SETUP, place, Some(&subject)).unwrap();
        let based = brief(&settings, &base.into(), place, None).unwrap();
        assert_eq!(setup.system, based.system);
        assert_eq!(
            system(&settings, &modes::ModeName::SETUP, place, None).unwrap(),
            based.system
        );
        let first = setup.first_message.unwrap();
        assert!(first.starts_with("Write the config.\n\n"), "{first}");
        assert!(first.contains("`shoal config reference`"), "{first}");
    }
    let repo = repository();
    let in_checkout = chat(ChatHome::Checkout(&repo), Delivery::Pushed);
    assert!(
        brief(
            &settings,
            &modes::ModeName::SETUP,
            in_checkout,
            Some(&subject)
        )
        .is_err()
    );
}

#[test]
fn a_chat_without_a_repository_is_told_it_runs_in_root_dir() {
    let place = Place::Chat {
        repo: None,
        home: ChatHome::Root(std::path::Path::new("/home/me/shoal")),
        delivery: Delivery::Pushed,
        reads: &[],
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
    let earlier_default = "You are working in Shoal workspace {workspace} on branch {branch} at {path}.\n\
             Follow the repository's instructions.";
    assert!(repeats_guidance(earlier_default));
    assert!(!repeats_guidance("Babysit {branch}."));
}

fn workspace() -> crate::model::Workspace {
    serde_json::from_value(serde_json::json!({
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "started_at": 0, "workdir": {"kind": "worktree", "path": "/work/topic", "workspace": {"id": "id", "name": "topic", "branch": "topic"}},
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
    let place = Place::Workspace {
        workspace: &linked,
        delivery: Delivery::Watched,
    };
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
fn review_instructions_keep_their_fixed_part_before_any_template() {
    let fields = ReviewFields {
        workspace: "fix-login",
        branch: "fix/login",
        path: "/state/reviews/7",
        base: "abc123",
    };
    let built_in = review_instructions(Some(review_base()), &fields);
    assert!(built_in.starts_with("You are reviewing the committed changes of Shoal workspace fix-login, on branch fix/login, checked out at /state/reviews/7."));
    assert!(
        built_in.contains("git diff abc123...HEAD --stat"),
        "{built_in}"
    );
    assert!(!built_in.contains("<!--"), "{built_in}");
    let replaced = review_instructions(Some("Follow .review/review.md in {path}."), &fields);
    assert!(replaced.contains("shoal review submit"), "{replaced}");
    assert!(replaced.ends_with("Follow .review/review.md in /state/reviews/7."));
    assert!(!replaced.contains("careful senior colleague"), "{replaced}");
    let instructions = review_instructions(None, &fields);
    assert!(
        !instructions.contains("careful senior colleague"),
        "{instructions}"
    );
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
    let repo = repository();
    let chat = brief(
        &configured,
        &"chat".into(),
        chat(ChatHome::Checkout(&repo), Delivery::Pushed),
        None,
    );
    let system = chat.unwrap().system;
    assert!(!system.contains("shoal run"), "{system}");
}
