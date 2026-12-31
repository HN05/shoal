use shoal_protocol::list_status::ListStatus;
use shoal_protocol::status_lines::{PostLine, PrLine, ReviewLine};
use shoal_protocol::threads::ThreadKind;

use super::*;

fn status_line(selector: &str, line: Line) -> StatusLine {
    StatusLine {
        selector: selector.parse().unwrap(),
        line,
    }
}

fn page(lines: Vec<StatusLine>) -> StatusLines {
    StatusLines {
        total: lines.len(),
        lines,
        next: None,
        partial: Vec::new(),
    }
}

fn rendered(lines: Vec<StatusLine>) -> Vec<String> {
    render(&page(lines), Palette::stdout(true))
}

fn space(name: &str, prs: Vec<LinkedPr>, blockers: Vec<Blocking>) -> Line {
    Line::Space(SpaceLine {
        name: name.into(),
        worktree: true,
        mode: None,
        agent: None,
        status: ListStatus::Working,
        machine: Some("m1".parse().unwrap()),
        prs,
        blockers,
    })
}

#[test]
fn a_space_line_names_its_machine_prs_and_blockers() {
    let pr = LinkedPr {
        selector: "pr4652".parse().unwrap(),
        state: PrState {
            state: Some(ItemState::Open),
            checks: Some(Checks::Passed),
            ..PrState::default()
        },
    };
    let blocker = Blocking::Entity {
        selector: "i4622".parse().unwrap(),
    };
    let line = status_line("s14", space("Pack old history", vec![pr], vec![blocker]));
    assert_eq!(
        rendered(vec![line]),
        ["s14  Pack old history  working · m1 · pr4652 open, checks passed · blocked by i4622"]
    );
}

#[test]
fn a_space_line_names_its_agent_s_profile_after_its_mode() {
    let Line::Space(line) = space("Plan the rollout", Vec::new(), Vec::new()) else {
        unreachable!("space builds a space line");
    };
    let line = Line::Space(SpaceLine {
        mode: Some(ModeName::PLAN),
        agent: Some("claude-work".into()),
        machine: None,
        ..line
    });
    assert_eq!(
        rendered(vec![status_line("s3", line)]),
        ["s3  Plan the rollout  plan · claude-work · working"]
    );
}

#[test]
fn a_task_space_s_line_names_it_a_task_with_its_status() {
    let task = Line::Task(TaskLine {
        name: "ci-test".into(),
        task: crate::model::SpaceTask::CiJob,
        status: ListStatus::Queued,
    });
    assert_eq!(
        rendered(vec![status_line("s9", task)]),
        ["s9  ci-test  task · queued"]
    );
}

#[test]
fn a_space_line_names_every_mode_but_a_worker_s_in_its_worktree() {
    let with_mode = |worktree: bool, mode: ModeName| {
        let Line::Space(line) = space("Plan the rollout", Vec::new(), Vec::new()) else {
            unreachable!("space builds a space line");
        };
        let line = Line::Space(SpaceLine {
            worktree,
            mode: Some(mode),
            machine: None,
            ..line
        });
        rendered(vec![status_line("s3", line)])
    };
    assert_eq!(
        with_mode(false, ModeName::PLAN),
        ["s3  Plan the rollout  plan · working"]
    );
    assert_eq!(
        with_mode(false, ModeName::CHAT),
        ["s3  Plan the rollout  chat · working"]
    );
    assert_eq!(
        with_mode(false, ModeName::DEFAULT),
        ["s3  Plan the rollout  worker · working"]
    );
    assert_eq!(
        with_mode(true, ModeName::DEFAULT),
        ["s3  Plan the rollout  working"]
    );
}

#[test]
fn selectors_and_names_line_up_in_columns() {
    let lines = rendered(vec![
        status_line("s3", space("three", Vec::new(), Vec::new())),
        status_line("s14", space("fourteen", Vec::new(), Vec::new())),
    ]);
    assert_eq!(
        lines,
        ["s3   three     working · m1", "s14  fourteen  working · m1",]
    );
}

#[test]
fn a_page_ends_with_how_many_it_shows_and_where_the_next_starts() {
    let mut lines = page(vec![status_line(
        "s6",
        space("six", Vec::new(), Vec::new()),
    )]);
    lines.total = 3;
    lines.next = Some("s6".parse().unwrap());
    let rendered = render(&lines, Palette::stdout(true));
    assert_eq!(rendered[1], "1 of 3 shown; more with --after s6");
}

#[test]
fn a_draft_pr_shows_as_draft_and_an_unreviewed_one_waits_for_review() {
    let pr = Line::Pr(PrLine {
        title: "Pack old history".into(),
        state: PrState {
            state: Some(ItemState::Open),
            draft: true,
            checks: Some(Checks::Failed {
                names: vec!["test".into(), "clippy".into()],
            }),
            review: Some(ReviewState::Unreviewed),
            ..PrState::default()
        },
    });
    assert_eq!(
        rendered(vec![status_line("pr4652", pr)]),
        ["pr4652  Pack old history  draft · test, clippy failed · review pending"]
    );
}

#[test]
fn a_pr_the_merge_queue_holds_shows_its_place_in_the_queue() {
    for (place, shown) in [
        (QueuePlace::Queued, "queued"),
        (QueuePlace::InBatch, "in batch"),
    ] {
        let pr = Line::Pr(PrLine {
            title: "Fix".into(),
            state: PrState {
                state: Some(ItemState::Open),
                queue: Some(place),
                checks: Some(Checks::Passed),
                ..PrState::default()
            },
        });
        assert_eq!(
            rendered(vec![status_line("pr12", pr)]),
            [format!("pr12  Fix  open · {shown} · checks passed")]
        );
    }
}

#[test]
fn a_merged_pr_leaves_out_its_checks_and_review() {
    let pr = Line::Pr(PrLine {
        title: "Done".into(),
        state: PrState {
            state: Some(ItemState::Merged),
            checks: Some(Checks::Pending),
            review: Some(ReviewState::Approved),
            ..PrState::default()
        },
    });
    assert_eq!(
        rendered(vec![status_line("pr7", pr)]),
        ["pr7  Done  merged"]
    );
}

#[test]
fn a_failed_run_lists_its_failed_jobs() {
    let run = Line::Ci(RunLine {
        workflow: Some("ci.yml".into()),
        state: RunState::Failed,
        failed_jobs: vec!["test".into(), "clippy".into()],
    });
    assert_eq!(
        rendered(vec![status_line("ci2765", run)]),
        ["ci2765  ci.yml  failed · test, clippy"]
    );
}

#[test]
fn a_thread_and_an_alert_name_the_party_they_concern() {
    let thread = Line::Thread(ThreadLine {
        name: "Lease race".into(),
        thread: ThreadKind::Request,
        resolved: None,
        waiting_on: Some(Party::Space {
            selector: "s14".parse().unwrap(),
        }),
    });
    let alert = Line::Alert(AlertLine {
        from: Party::Space {
            selector: "s3".parse().unwrap(),
        },
        to: vec![Party::User],
        read: false,
        message: "Network is back".into(),
    });
    let lines = rendered(vec![status_line("t5", thread), status_line("a7", alert)]);
    assert_eq!(
        lines,
        [
            "t5  Lease race           request · waiting on s14",
            "a7  from s3 to the user  unread · Network is back",
        ]
    );
}

#[test]
fn a_post_names_its_sender_and_a_review_its_workspace() {
    let post = Line::Post(PostLine {
        from: Party::User,
        text: "Postgres or SQLite?".into(),
    });
    let review = Line::Review(ReviewLine {
        workspace: "fix-login".into(),
        status: "finished: 1 blocker".into(),
    });
    let lines = rendered(vec![
        status_line("s3/t2/post1", post),
        status_line("s3/review2", review),
    ]);
    assert_eq!(
        lines,
        [
            "s3/t2/post1  from the user  Postgres or SQLite?",
            "s3/review2   fix-login      finished: 1 blocker",
        ]
    );
}

#[test]
fn machines_and_repositories_count_what_they_hold() {
    let machine = Line::Machine(MachineLine {
        name: "MacBook".into(),
        online: true,
        agents: 1,
        memory_free: None,
        paused: false,
    });
    let repository = Line::Repository(RepositoryLine {
        name: "shoal".into(),
        spaces: 4,
        open_prs: Some(7),
        more_prs: false,
    });
    let lines = rendered(vec![
        status_line("m1", machine),
        status_line("r12", repository),
    ]);
    assert_eq!(
        lines,
        [
            "MacBook (m1)  online · 1 agent",
            "shoal (r12)   4 spaces · 7 open PRs",
        ]
    );
}

#[test]
fn a_machine_or_repository_beside_other_kinds_keeps_its_name_before_its_selector() {
    let repository = Line::Repository(RepositoryLine {
        name: "shoal".into(),
        spaces: 1,
        open_prs: None,
        more_prs: false,
    });
    let lines = rendered(vec![
        status_line("s3", space("three", Vec::new(), Vec::new())),
        status_line("r1", repository),
    ]);
    assert_eq!(
        lines,
        [
            "s3          three  working · m1",
            "shoal (r1)         1 space",
        ]
    );
}

#[test]
fn an_unread_entity_says_why() {
    let unread = Line::Unread {
        error: "r9 is registered on another machine".into(),
    };
    assert_eq!(
        rendered(vec![status_line("r9/i7", unread)]),
        ["r9/i7  unread: r9 is registered on another machine"]
    );
}

#[test]
fn a_repository_whose_forge_listed_only_its_newest_prs_counts_at_least_them() {
    let repository = Line::Repository(RepositoryLine {
        name: "shoal".into(),
        spaces: 1,
        open_prs: Some(1000),
        more_prs: true,
    });
    assert_eq!(
        rendered(vec![status_line("r12", repository)]),
        ["shoal (r12)  1 space · 1000+ open PRs"]
    );
}
