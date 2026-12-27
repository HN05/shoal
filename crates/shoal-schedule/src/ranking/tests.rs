use super::*;
use crate::{snapshot::PINNED, warmth::AwaitedWarming};
use shoal_protocol::rank::{Band, Last};

const NOW: i64 = 100_000;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn space(snapshot: &mut Snapshot, id: &str, tier: Tier, created: i64) {
    snapshot.spaces.insert(
        id.into(),
        Space {
            label: format!("#{id}"),
            priority: None,
            tier,
            steps: Steps::default(),
            created_at: at(created),
            awaits_seed: false,
        },
    );
}

/// Jobs and launches await the cache [`seed`] warms.
fn entry(snapshot: &mut Snapshot, id: &str, work: Work) {
    let awaits = match &work {
        Work::Job { .. } | Work::Launch { .. } | Work::Restore { .. } => awaiting(&["target"]),
        Work::OneShot { .. } | Work::SeedBuild { .. } => Vec::new(),
    };
    let arrival = snapshot.entries.len();
    snapshot.entries.push(Entry {
        id: id.into(),
        name: id.into(),
        priority: None,
        work,
        queued_at: at(NOW),
        arrival,
        repository: None,
        areas: Vec::new(),
        scarcity: PINNED,
        awaits,
    });
}

fn awaiting(caches: &[&str]) -> Vec<AwaitedWarming> {
    let awaited = |cache: &&str| AwaitedWarming {
        cache: (*cache).into(),
        until: None,
    };
    caches.iter().map(awaited).collect()
}

/// The seed build of the cache every job and launch awaits by default.
fn seed() -> Work {
    warming("target")
}

fn warming(cache: &str) -> Work {
    Work::SeedBuild {
        cache: cache.into(),
    }
}

fn edge(snapshot: &mut Snapshot, waiting: &str, on: &str, dependency: Dependency) {
    snapshot.edges.push(Edge {
        waiting: Node::Space(waiting.into()),
        on: Node::Space(on.into()),
        dependency,
        carries: Carries::Rank,
    });
}

fn restore(space: &str) -> Work {
    Work::Restore {
        space: space.into(),
    }
}

fn launch(space: Option<&str>) -> Work {
    Work::Launch {
        space: space.map(Into::into),
    }
}

fn snapshot() -> Snapshot {
    Snapshot::default()
}

fn order(snapshot: &Snapshot) -> Vec<String> {
    (Ranking.rank(snapshot).into_iter())
        .map(|ranked| ranked.id.to_string())
        .collect()
}

fn rank_of(snapshot: &Snapshot, id: &str) -> QueueRank {
    (Ranking.rank(snapshot).into_iter())
        .find(|ranked| ranked.id.as_str() == id)
        .unwrap()
        .rank
}

fn tiered(tier: Tier, tier_from: Option<InheritedRank>) -> QueueRank {
    QueueRank {
        priority: Priority::NORMAL,
        priority_from: None,
        tier,
        tier_from,
        shared_areas: Vec::new(),
        last: None,
    }
}

fn prioritize(snapshot: &mut Snapshot, id: &str, priority: Priority) {
    snapshot
        .spaces
        .get_mut(&SpaceId::from(id))
        .unwrap()
        .priority = Some(priority);
}

fn inherited(from: &str, dependency: Dependency) -> Option<InheritedRank> {
    Some(InheritedRank {
        from: from.into(),
        dependency,
    })
}

#[test]
fn finishing_work_goes_before_started_work_before_new_work() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "fresh", Tier::New, 1);
    space(&mut snapshot, "worked", Tier::Started, 2);
    space(&mut snapshot, "reviewed", Tier::Finishing, 3);
    entry(&mut snapshot, "launch", launch(None));
    entry(&mut snapshot, "into-fresh", launch(Some("fresh")));
    entry(&mut snapshot, "worked", restore("worked"));
    entry(&mut snapshot, "reviewed", restore("reviewed"));
    assert_eq!(
        order(&snapshot),
        ["reviewed", "worked", "into-fresh", "launch"]
    );
    assert_eq!(rank_of(&snapshot, "reviewed").tier, Tier::Finishing);
    assert_eq!(rank_of(&snapshot, "launch").tier, Tier::New);
}

#[test]
fn within_a_tier_steps_done_then_the_older_space_then_arrival_decide() {
    let mut snapshot = snapshot();
    for (id, created) in [("young", 5), ("old", 1), ("planned", 9), ("later", 1)] {
        space(&mut snapshot, id, Tier::Started, created);
    }
    let planned = snapshot.spaces.get_mut(&SpaceId::from("planned")).unwrap();
    planned.steps = Steps { done: 1, total: 3 };
    entry(&mut snapshot, "young", restore("young"));
    entry(&mut snapshot, "old", restore("old"));
    entry(&mut snapshot, "planned", restore("planned"));
    entry(&mut snapshot, "later", restore("later"));
    assert_eq!(order(&snapshot), ["planned", "old", "later", "young"]);
}

#[test]
fn a_larger_share_of_steps_done_goes_first_whatever_the_counts() {
    assert_eq!(
        Steps { done: 2, total: 3 }.cmp_share(Steps { done: 3, total: 5 }),
        Ordering::Greater
    );
    assert_eq!(
        Steps { done: 0, total: 0 }.cmp_share(Steps { done: 0, total: 4 }),
        Ordering::Equal
    );
}

#[test]
fn an_entry_keeps_its_tier_however_long_it_waits() {
    let mut snapshot = snapshot();
    for (id, waited) in [("hours", 3 * 3600), ("day", 86_400)] {
        entry(&mut snapshot, id, launch(None));
        snapshot.entries.last_mut().unwrap().queued_at = at(NOW - waited);
    }
    space(&mut snapshot, "finishing", Tier::Finishing, 1);
    entry(&mut snapshot, "finishing", restore("finishing"));
    snapshot.entries.last_mut().unwrap().queued_at = at(NOW - 86_400);
    assert_eq!(rank_of(&snapshot, "day").tier, Tier::New);
    assert_eq!(rank_of(&snapshot, "finishing").tier, Tier::Finishing);
    assert_eq!(order(&snapshot), ["finishing", "day", "hours"]);
}

#[test]
fn work_waited_on_takes_the_rank_of_what_waits_transitively() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "parent", Tier::Finishing, 1);
    space(&mut snapshot, "child", Tier::Started, 2);
    space(&mut snapshot, "base", Tier::New, 3);
    space(&mut snapshot, "other", Tier::Started, 0);
    edge(&mut snapshot, "parent", "child", Dependency::Parent);
    edge(&mut snapshot, "child", "base", Dependency::Stacked);
    entry(&mut snapshot, "other", restore("other"));
    entry(&mut snapshot, "base", launch(Some("base")));
    assert_eq!(order(&snapshot), ["base", "other"]);
    assert_eq!(
        rank_of(&snapshot, "base"),
        tiered(Tier::Finishing, inherited("#child", Dependency::Stacked))
    );
}

#[test]
fn a_launch_without_a_space_passes_its_rank_to_what_blocks_it() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "blocker", Tier::New, 1);
    entry(&mut snapshot, "blocked", launch(None));
    snapshot.entries[0].priority = Some(Priority::URGENT);
    entry(&mut snapshot, "blocker", launch(Some("blocker")));
    snapshot.edges.push(Edge {
        waiting: Node::Entry("blocked".into()),
        on: Node::Space("blocker".into()),
        dependency: Dependency::Blocked,
        carries: Carries::Rank,
    });
    assert_eq!(
        rank_of(&snapshot, "blocker"),
        QueueRank {
            priority: Priority::URGENT,
            priority_from: inherited("blocked", Dependency::Blocked),
            ..tiered(Tier::New, None)
        }
    );
}

#[test]
fn rank_flows_only_from_waiting_work_to_what_it_waits_on() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "waiting", Tier::New, 1);
    space(&mut snapshot, "awaited", Tier::Finishing, 2);
    edge(&mut snapshot, "waiting", "awaited", Dependency::Blocked);
    entry(&mut snapshot, "waiting", launch(Some("waiting")));
    assert_eq!(rank_of(&snapshot, "waiting"), tiered(Tier::New, None));
}

#[test]
fn cycles_of_waiting_work_settle() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "a", Tier::Finishing, 1);
    space(&mut snapshot, "b", Tier::New, 2);
    edge(&mut snapshot, "a", "b", Dependency::Blocked);
    edge(&mut snapshot, "b", "a", Dependency::Blocked);
    entry(&mut snapshot, "b", launch(Some("b")));
    assert_eq!(rank_of(&snapshot, "b").tier, Tier::Finishing);
}

#[test]
fn a_job_ranks_with_the_highest_space_it_serves_and_goes_ahead_of_its_agent() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "low", Tier::New, 1);
    space(&mut snapshot, "high", Tier::Started, 2);
    space(&mut snapshot, "older", Tier::Started, 0);
    entry(&mut snapshot, "high", restore("high"));
    entry(&mut snapshot, "older", restore("older"));
    entry(
        &mut snapshot,
        "job",
        Work::Job {
            run: None,
            tier: Tier::New,
            spaces: vec!["low".into(), "high".into()],
            default_branch: false,
        },
    );
    entry(
        &mut snapshot,
        "alone",
        Work::Job {
            run: None,
            tier: Tier::New,
            spaces: Vec::new(),
            default_branch: false,
        },
    );
    assert_eq!(order(&snapshot), ["older", "job", "high", "alone"]);
    assert_eq!(
        rank_of(&snapshot, "job"),
        tiered(Tier::Started, inherited("#high", Dependency::Serves))
    );
}

#[test]
fn a_job_on_an_open_pr_keeps_its_own_tier_above_its_spaces() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "fresh", Tier::New, 1);
    entry(
        &mut snapshot,
        "job",
        Work::Job {
            run: None,
            tier: Tier::Checking,
            spaces: vec!["fresh".into()],
            default_branch: false,
        },
    );
    assert_eq!(rank_of(&snapshot, "job"), tiered(Tier::Checking, None));
}

#[test]
fn a_default_branch_job_keeps_the_default_priority_when_it_serves_a_low_priority_space() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "merged", Tier::Finishing, 1);
    prioritize(&mut snapshot, "merged", Priority::LOW);
    space(&mut snapshot, "newer", Tier::Finishing, 2);
    let job = |space: &str, default_branch| Work::Job {
        run: None,
        tier: Tier::Checking,
        spaces: vec![space.into()],
        default_branch,
    };
    entry(&mut snapshot, "pr", job("newer", false));
    entry(&mut snapshot, "main", job("merged", true));
    assert_eq!(order(&snapshot), ["main", "pr"]);
    assert_eq!(rank_of(&snapshot, "main").priority, Priority::NORMAL);
}

#[test]
fn a_checking_job_goes_ahead_of_other_spaces_agents_with_open_prs() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "older", Tier::Finishing, 1);
    space(&mut snapshot, "checked", Tier::Finishing, 2);
    entry(&mut snapshot, "restore", restore("older"));
    entry(
        &mut snapshot,
        "job",
        Work::Job {
            run: None,
            tier: Tier::Checking,
            spaces: vec!["checked".into()],
            default_branch: false,
        },
    );
    assert_eq!(order(&snapshot), ["job", "restore"]);
}

#[test]
fn a_candidates_job_goes_ahead_of_a_prs_job_and_a_started_agents_command() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "started", Tier::Started, 1);
    space(&mut snapshot, "checked", Tier::Finishing, 2);
    let command = Work::OneShot {
        space: Some("started".into()),
    };
    entry(&mut snapshot, "command", command);
    let pull = Work::Job {
        run: None,
        tier: Tier::Checking,
        spaces: vec!["checked".into()],
        default_branch: false,
    };
    entry(&mut snapshot, "pr", pull);
    entry(&mut snapshot, "candidate", spaceless_job(Tier::Merging));
    assert_eq!(order(&snapshot), ["candidate", "pr", "command"]);
}

#[test]
fn a_conflicting_job_starts_after_the_rest_of_its_priority_however_long_it_waited() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "rebasing", Tier::Finishing, 1);
    space(&mut snapshot, "urgent", Tier::Finishing, 2);
    prioritize(&mut snapshot, "urgent", Priority::URGENT);
    let conflicting = |space: &str| Work::Job {
        run: None,
        tier: Tier::Conflicting,
        spaces: vec![space.into()],
        default_branch: false,
    };
    entry(&mut snapshot, "conflicting", conflicting("rebasing"));
    entry(&mut snapshot, "urgent-conflicting", conflicting("urgent"));
    entry(&mut snapshot, "launch", launch(None));
    snapshot.entries[0].queued_at = at(NOW - 3 * 3600);
    snapshot.edges.push(Edge {
        waiting: Node::Space("rebasing".into()),
        on: Node::Entry("conflicting".into()),
        dependency: Dependency::Blocked,
        carries: Carries::Rank,
    });
    assert_eq!(
        order(&snapshot),
        ["urgent-conflicting", "launch", "conflicting"]
    );
    assert_eq!(
        rank_of(&snapshot, "conflicting"),
        tiered(Tier::Conflicting, None)
    );
}

#[test]
fn a_review_ranks_with_its_workspace_and_what_that_inherits() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "parent", Tier::Finishing, 1);
    space(&mut snapshot, "child", Tier::New, 2);
    edge(&mut snapshot, "parent", "child", Dependency::Parent);
    entry(&mut snapshot, "launch", launch(None));
    entry(
        &mut snapshot,
        "review",
        Work::OneShot {
            space: Some("child".into()),
        },
    );
    assert_eq!(order(&snapshot), ["review", "launch"]);
    assert_eq!(
        rank_of(&snapshot, "review"),
        tiered(Tier::Finishing, inherited("#child", Dependency::Serves))
    );
}

#[test]
fn a_job_that_work_is_blocked_on_takes_that_works_rank() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "blocked", Tier::Finishing, 1);
    entry(
        &mut snapshot,
        "main-job",
        Work::Job {
            run: None,
            tier: Tier::New,
            spaces: Vec::new(),
            default_branch: false,
        },
    );
    snapshot.edges.push(Edge {
        waiting: Node::Space("blocked".into()),
        on: Node::Entry("main-job".into()),
        dependency: Dependency::Blocked,
        carries: Carries::Rank,
    });
    assert_eq!(
        rank_of(&snapshot, "main-job"),
        tiered(Tier::Finishing, inherited("#blocked", Dependency::Blocked))
    );
}

#[test]
fn a_job_ranks_with_the_space_that_orders_first_among_equal_tiers() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "workspace", Tier::Started, 1);
    space(&mut snapshot, "chat", Tier::Started, 2);
    let chat = snapshot.spaces.get_mut(&SpaceId::from("chat")).unwrap();
    chat.steps = Steps { done: 2, total: 3 };
    entry(&mut snapshot, "chat", restore("chat"));
    entry(
        &mut snapshot,
        "job",
        Work::Job {
            run: None,
            tier: Tier::New,
            spaces: vec!["workspace".into(), "chat".into()],
            default_branch: false,
        },
    );
    assert_eq!(order(&snapshot), ["job", "chat"]);
    assert_eq!(
        rank_of(&snapshot, "job").tier_from,
        inherited("#chat", Dependency::Serves)
    );
}

#[test]
fn work_ranks_with_the_tier_of_its_space_however_long_it_waits() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "worked", Tier::Started, 1);
    entry(
        &mut snapshot,
        "review",
        Work::OneShot {
            space: Some("worked".into()),
        },
    );
    entry(&mut snapshot, "launch", launch(Some("worked")));
    for entry in &mut snapshot.entries {
        entry.queued_at = at(NOW - 3 * 3600);
    }
    assert_eq!(
        rank_of(&snapshot, "review"),
        tiered(Tier::Started, inherited("#worked", Dependency::Serves))
    );
    assert_eq!(rank_of(&snapshot, "launch"), tiered(Tier::Started, None));
}

#[test]
fn priority_goes_before_tier_and_a_launch_keeps_the_one_it_was_queued_with() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "reviewed", Tier::Finishing, 1);
    space(&mut snapshot, "fresh", Tier::New, 2);
    space(&mut snapshot, "unwanted", Tier::Finishing, 3);
    prioritize(&mut snapshot, "fresh", Priority::URGENT);
    prioritize(&mut snapshot, "unwanted", Priority::LOW);
    entry(&mut snapshot, "unwanted", restore("unwanted"));
    entry(&mut snapshot, "reviewed", restore("reviewed"));
    entry(&mut snapshot, "fresh", launch(Some("fresh")));
    entry(&mut snapshot, "new", launch(None));
    snapshot.entries[3].priority = Some(Priority::try_from(60).unwrap());
    assert_eq!(order(&snapshot), ["fresh", "new", "reviewed", "unwanted"]);
}

#[test]
fn priority_and_tier_flow_to_waited_on_work_each_from_where_it_is_highest() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "urgent", Tier::New, 1);
    space(&mut snapshot, "reviewed", Tier::Finishing, 2);
    space(&mut snapshot, "base", Tier::New, 3);
    prioritize(&mut snapshot, "urgent", Priority::URGENT);
    edge(&mut snapshot, "urgent", "base", Dependency::Blocked);
    edge(&mut snapshot, "reviewed", "base", Dependency::Stacked);
    entry(&mut snapshot, "base", restore("base"));
    assert_eq!(
        rank_of(&snapshot, "base"),
        QueueRank {
            priority: Priority::URGENT,
            priority_from: inherited("#urgent", Dependency::Blocked),
            tier: Tier::Finishing,
            tier_from: inherited("#reviewed", Dependency::Stacked),
            shared_areas: Vec::new(),
            last: None,
        }
    );
}

#[test]
fn a_chat_passes_its_children_only_a_priority_set_on_it() {
    let mut snapshot = snapshot();
    for (id, created) in [("chat", 1), ("set", 2), ("child", 3), ("other", 4)] {
        space(&mut snapshot, id, Tier::New, created);
    }
    snapshot
        .spaces
        .get_mut(&SpaceId::from("chat"))
        .unwrap()
        .tier = Tier::Finishing;
    prioritize(&mut snapshot, "set", Priority::URGENT);
    let urgent_child = Priority::try_from(70).unwrap();
    prioritize(&mut snapshot, "chat", urgent_child);
    for (parent, child) in [("chat", "child"), ("set", "other")] {
        snapshot.edges.push(Edge {
            waiting: Node::Space(parent.into()),
            on: Node::Space(child.into()),
            dependency: Dependency::Parent,
            carries: Carries::SetPriority,
        });
    }
    // The chat's set priority is passed on, its tier and what it inherits not.
    edge(&mut snapshot, "set", "chat", Dependency::Blocked);
    entry(&mut snapshot, "child", restore("child"));
    entry(&mut snapshot, "other", restore("other"));
    let child = rank_of(&snapshot, "child");
    assert_eq!((child.priority, child.tier), (urgent_child, Tier::Started));
    assert_eq!(child.priority_from, inherited("#chat", Dependency::Parent));
    assert_eq!(rank_of(&snapshot, "other").priority, Priority::URGENT);
}

#[test]
fn a_chat_passes_on_a_priority_its_parent_passed_it() {
    let mut snapshot = snapshot();
    for (id, created) in [("top", 1), ("sub", 2), ("worker", 3)] {
        space(&mut snapshot, id, Tier::New, created);
    }
    prioritize(&mut snapshot, "top", Priority::URGENT);
    for (parent, child) in [("top", "sub"), ("sub", "worker")] {
        snapshot.edges.push(Edge {
            waiting: Node::Space(parent.into()),
            on: Node::Space(child.into()),
            dependency: Dependency::Parent,
            carries: Carries::SetPriority,
        });
    }
    entry(&mut snapshot, "worker", restore("worker"));
    let worker = rank_of(&snapshot, "worker");
    assert_eq!(worker.priority, Priority::URGENT);
    assert_eq!(worker.priority_from, inherited("#sub", Dependency::Parent));
}

#[test]
fn a_job_takes_the_priority_of_the_space_it_serves_even_when_lower() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "unwanted", Tier::New, 1);
    prioritize(&mut snapshot, "unwanted", Priority::LOW);
    entry(
        &mut snapshot,
        "job",
        Work::Job {
            run: None,
            tier: Tier::New,
            spaces: vec!["unwanted".into()],
            default_branch: false,
        },
    );
    entry(&mut snapshot, "launch", launch(None));
    assert_eq!(order(&snapshot), ["launch", "job"]);
    assert_eq!(
        rank_of(&snapshot, "job").priority_from,
        inherited("#unwanted", Dependency::Serves)
    );
}

#[test]
fn a_job_its_lower_priority_space_waits_on_keeps_that_priority() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "unwanted", Tier::New, 1);
    prioritize(&mut snapshot, "unwanted", Priority::LOW);
    snapshot.edges.push(Edge {
        waiting: Node::Space("unwanted".into()),
        on: Node::Entry("job".into()),
        dependency: Dependency::Blocked,
        carries: Carries::Rank,
    });
    entry(
        &mut snapshot,
        "job",
        Work::Job {
            run: None,
            tier: Tier::New,
            spaces: vec!["unwanted".into()],
            default_branch: false,
        },
    );
    entry(&mut snapshot, "launch", launch(None));
    assert_eq!(order(&snapshot), ["launch", "job"]);
    assert_eq!(rank_of(&snapshot, "job").priority, Priority::LOW);
}

#[test]
fn a_launch_ranks_its_space_with_its_priority_until_the_space_has_its_own() {
    let mut snapshot = snapshot();
    for (id, created) in [("unread", 1), ("set", 2)] {
        space(&mut snapshot, id, Tier::New, created);
    }
    prioritize(&mut snapshot, "set", Priority::LOW);
    for id in ["unread", "set"] {
        entry(&mut snapshot, id, launch(Some(id)));
        snapshot.entries.last_mut().unwrap().priority = Some(Priority::URGENT);
    }
    assert_eq!(rank_of(&snapshot, "unread").priority, Priority::URGENT);
    assert_eq!(rank_of(&snapshot, "set").priority, Priority::LOW);
}

#[test]
fn spaces_order_as_their_agents_would_start_with_what_waits_on_them() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "new", Tier::New, 1);
    space(&mut snapshot, "finishing", Tier::Finishing, 2);
    space(&mut snapshot, "low", Tier::Finishing, 3);
    space(&mut snapshot, "blocker", Tier::New, 4);
    space(&mut snapshot, "waiting", Tier::Finishing, 5);
    prioritize(&mut snapshot, "low", Priority::LOW);
    // Finishing work waits on the blocker, which ranks with it.
    edge(&mut snapshot, "waiting", "blocker", Dependency::Blocked);
    let ids: Vec<SpaceId> = ["new", "low", "blocker", "finishing"]
        .into_iter()
        .map(Into::into)
        .collect();
    let ordered: Vec<(String, Priority)> = (Ranking.spaces_in_order(&snapshot, &ids).into_iter())
        .map(|(id, priority)| (id.to_string(), priority))
        .collect();
    assert_eq!(
        ordered,
        [
            ("finishing".into(), Priority::NORMAL),
            ("blocker".into(), Priority::NORMAL),
            ("new".into(), Priority::NORMAL),
            ("low".into(), Priority::LOW),
        ]
    );
}

fn launch_in_areas(snapshot: &mut Snapshot, id: &str, repo: &str, areas: &[&str]) {
    let created = snapshot.entries.len() as i64;
    space(snapshot, id, Tier::New, created);
    launch_in_space(snapshot, id, repo, areas);
}

fn launch_in_space(snapshot: &mut Snapshot, id: &str, repo: &str, areas: &[&str]) {
    entry(snapshot, id, launch(Some(id)));
    let entry = snapshot.entries.last_mut().unwrap();
    entry.repository = Some(repo.into());
    entry.areas = areas.iter().map(|area| area.to_string()).collect();
}

fn occupy(snapshot: &mut Snapshot, repo: &str, area: &str, holders: &[&str]) {
    let occupied = snapshot.occupied.entry(repo.into()).or_default();
    let spaces = holders.iter().map(|&id| SpaceId::from(id));
    occupied.entry(area.into()).or_default().extend(spaces);
}

#[test]
fn a_launch_sharing_fewer_areas_with_workspaces_goes_first_within_its_tier() {
    let mut snapshot = snapshot();
    for (id, created) in [("daemon", 1), ("cli", 2), ("both", 3)] {
        space(&mut snapshot, id, Tier::Started, created);
    }
    occupy(&mut snapshot, "repo", "area/daemon", &["daemon", "both"]);
    occupy(&mut snapshot, "repo", "area/cli", &["cli"]);
    occupy(&mut snapshot, "other", "area/docs", &["daemon"]);
    launch_in_areas(&mut snapshot, "two", "repo", &["area/cli", "area/daemon"]);
    launch_in_areas(&mut snapshot, "one", "repo", &["area/daemon", "area/docs"]);
    // Another repository's areas overlap nothing, and unlabelled work
    // overlaps nothing.
    launch_in_areas(&mut snapshot, "elsewhere", "other", &["area/cli"]);
    launch_in_areas(&mut snapshot, "unlabelled", "repo", &[]);
    assert_eq!(order(&snapshot), ["elsewhere", "unlabelled", "one", "two"]);
    assert_eq!(
        rank_of(&snapshot, "one").shared_areas,
        [SharedArea {
            area: "area/daemon".into(),
            spaces: vec!["#daemon".into(), "#both".into()],
        }]
    );
    assert!(rank_of(&snapshot, "elsewhere").shared_areas.is_empty());
}

#[test]
fn priority_and_tier_go_before_shared_areas() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "daemon", Tier::Started, 1);
    occupy(&mut snapshot, "repo", "area/daemon", &["daemon"]);
    launch_in_areas(&mut snapshot, "free", "repo", &["area/cli"]);
    launch_in_areas(&mut snapshot, "urgent", "repo", &["area/daemon"]);
    snapshot.entries[1].priority = Some(Priority::URGENT);
    launch_in_areas(&mut snapshot, "awaited", "repo", &["area/daemon"]);
    // Finishing work waits on it, which raises its tier.
    space(&mut snapshot, "waiting", Tier::Finishing, 9);
    edge(&mut snapshot, "waiting", "awaited", Dependency::Blocked);
    assert_eq!(order(&snapshot), ["urgent", "awaited", "free"]);
}

#[test]
fn shared_areas_order_only_launches_of_new_workspaces_by_the_others_areas() {
    let mut snapshot = snapshot();
    for (id, created) in [("daemon", 1), ("into", 2)] {
        space(&mut snapshot, id, Tier::Started, created);
    }
    occupy(&mut snapshot, "repo", "area/daemon", &["daemon", "into"]);
    // A workspace an agent worked in has its branch already.
    launch_in_space(&mut snapshot, "into", "repo", &["area/daemon"]);
    // A new workspace's own issue is no other work's.
    launch_in_areas(&mut snapshot, "new", "repo", &["area/daemon"]);
    occupy(&mut snapshot, "repo", "area/daemon", &["new"]);
    launch_in_areas(&mut snapshot, "alone", "repo", &["area/cli"]);
    occupy(&mut snapshot, "repo", "area/cli", &["alone"]);
    assert!(rank_of(&snapshot, "into").shared_areas.is_empty());
    assert_eq!(
        rank_of(&snapshot, "new").shared_areas,
        [SharedArea {
            area: "area/daemon".into(),
            spaces: vec!["#daemon".into(), "#into".into()],
        }]
    );
    assert!(rank_of(&snapshot, "alone").shared_areas.is_empty());
}

fn in_repository(snapshot: &mut Snapshot, id: &str, repository: &str) {
    let entry = (snapshot.entries.iter_mut()).find(|entry| entry.id.as_str() == id);
    entry.unwrap().repository = Some(repository.into());
}

fn run_job(run: u64, space: &str, leads: bool) -> Work {
    use shoal_protocol::forge::items::{link::LinkKind, reference::ItemRef};
    let url = format!("https://forge.example/team/repo/actions/runs/{run}");
    let run = ItemRef::parse_kind(LinkKind::Ci, &url).unwrap();
    Work::Job {
        run: Some(RunPlace { run, leads }),
        tier: Tier::Checking,
        spaces: vec![space.into()],
        default_branch: false,
    }
}

#[test]
fn a_run_s_workspace_job_starts_before_its_container_jobs_and_runs_keep_their_order() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "pr", Tier::Started, 1);
    entry(&mut snapshot, "first-container", run_job(1, "pr", false));
    entry(&mut snapshot, "other-run", run_job(2, "pr", false));
    entry(&mut snapshot, "first-workspace", run_job(1, "pr", true));
    entry(&mut snapshot, "second-container", run_job(1, "pr", false));
    assert_eq!(
        order(&snapshot),
        [
            "first-workspace",
            "other-run",
            "first-container",
            "second-container"
        ]
    );
}

#[test]
fn a_run_s_workspace_job_starts_first_also_when_it_serves_no_space_and_queued_last() {
    let mut snapshot = snapshot();
    entry(&mut snapshot, "container", spaceless_run_job(1, false));
    snapshot.entries[0].queued_at = at(NOW - 3600);
    entry(&mut snapshot, "other-run", spaceless_run_job(2, false));
    snapshot.entries[1].queued_at = at(NOW - 1800);
    entry(&mut snapshot, "workspace", spaceless_run_job(1, true));
    assert_eq!(order(&snapshot), ["workspace", "other-run", "container"]);
}

fn spaceless_run_job(run: u64, leads: bool) -> Work {
    let Work::Job { run, tier, .. } = run_job(run, "pr", leads) else {
        unreachable!("run_job makes a job")
    };
    Work::Job {
        run,
        tier,
        spaces: Vec::new(),
        default_branch: false,
    }
}

fn spaceless_job(tier: Tier) -> Work {
    Work::Job {
        run: None,
        tier,
        spaces: Vec::new(),
        default_branch: false,
    }
}

#[test]
fn a_seed_build_nothing_needs_ranks_last_and_says_so() {
    let mut snapshot = snapshot();
    entry(&mut snapshot, "seed", seed());
    in_repository(&mut snapshot, "seed", "a");
    space(&mut snapshot, "fresh", Tier::New, 1);
    prioritize(&mut snapshot, "fresh", Priority::LOW);
    entry(&mut snapshot, "launch", launch(Some("fresh")));
    in_repository(&mut snapshot, "launch", "b");
    assert_eq!(order(&snapshot), ["launch", "seed"]);
    let rank = rank_of(&snapshot, "seed");
    assert_eq!(rank.last, Some(Last::SeedBuild), "the rank names why");
    assert_eq!(rank.band(), Band::Unranked);
}

#[test]
fn a_seed_build_goes_just_ahead_of_the_first_work_that_needs_it_at_its_rank() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "pr", Tier::Finishing, 1);
    prioritize(&mut snapshot, "pr", Priority::URGENT);
    entry(&mut snapshot, "pr", restore("pr"));
    space(&mut snapshot, "fresh", Tier::New, 2);
    entry(&mut snapshot, "launch", launch(Some("fresh")));
    entry(&mut snapshot, "job", spaceless_job(Tier::Checking));
    entry(&mut snapshot, "seed", seed());
    for id in ["pr", "launch", "job", "seed"] {
        in_repository(&mut snapshot, id, "a");
    }
    assert_eq!(order(&snapshot), ["pr", "seed", "job", "launch"]);
    let rank = rank_of(&snapshot, "seed");
    let checking = Band::Ranked {
        priority: Priority::NORMAL,
        tier: Tier::Checking,
    };
    assert_eq!(rank.band(), checking, "it displaces what the job would");
    assert_eq!(rank.priority_from, inherited("job", Dependency::Serves));
    assert_eq!(rank.tier_from, inherited("job", Dependency::Serves));
    assert_eq!(rank.last, None);
}

#[test]
fn a_seed_build_goes_ahead_of_a_launch_whose_worktree_is_yet_to_be_made() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "pending", Tier::New, 1);
    prioritize(&mut snapshot, "pending", Priority::URGENT);
    snapshot
        .spaces
        .get_mut(&SpaceId::from("pending"))
        .unwrap()
        .awaits_seed = true;
    entry(&mut snapshot, "launch", launch(Some("pending")));
    entry(&mut snapshot, "job", spaceless_job(Tier::Checking));
    entry(&mut snapshot, "seed", seed());
    for id in ["launch", "job", "seed"] {
        in_repository(&mut snapshot, id, "a");
    }
    assert_eq!(order(&snapshot), ["seed", "launch", "job"]);
    let rank = rank_of(&snapshot, "seed");
    assert_eq!(rank.priority, Priority::URGENT);
    assert_eq!(
        rank.priority_from,
        inherited("#pending", Dependency::Serves)
    );
}

#[test]
fn a_seed_build_goes_ahead_of_no_work_whose_build_inputs_a_snapshot_has() {
    let mut snapshot = snapshot();
    entry(&mut snapshot, "ready", spaceless_job(Tier::Checking));
    entry(&mut snapshot, "awaiting", spaceless_job(Tier::Checking));
    entry(&mut snapshot, "seed", seed());
    for id in ["ready", "awaiting", "seed"] {
        in_repository(&mut snapshot, id, "a");
    }
    snapshot.entries[0].awaits.clear();

    let ranked = Ranking.rank(&snapshot);

    let awaiting: Vec<(&str, usize)> = (ranked.iter())
        .map(|ranked| (ranked.id.as_str(), ranked.awaits.len()))
        .collect();
    assert_eq!(awaiting, [("ready", 0), ("seed", 0), ("awaiting", 1)]);
}

#[test]
fn each_cache_s_seed_build_goes_ahead_of_the_first_work_that_awaits_that_cache() {
    let mut snapshot = snapshot();
    entry(&mut snapshot, "frontend", spaceless_job(Tier::Checking));
    snapshot.entries[0].awaits = awaiting(&["node"]);
    entry(&mut snapshot, "both", spaceless_job(Tier::Checking));
    snapshot.entries[1].awaits = awaiting(&["target", "node"]);
    entry(&mut snapshot, "target", warming("target"));
    entry(&mut snapshot, "node", warming("node"));
    entry(&mut snapshot, "go", warming("go"));
    for id in ["frontend", "both", "target", "node", "go"] {
        in_repository(&mut snapshot, id, "a");
    }

    assert_eq!(
        order(&snapshot),
        ["node", "frontend", "target", "both", "go"]
    );
    assert_eq!(rank_of(&snapshot, "go").last, Some(Last::SeedBuild));
}

#[test]
fn a_seed_build_goes_ahead_of_a_command_that_awaits_its_cache() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "worked", Tier::Started, 1);
    prioritize(&mut snapshot, "worked", Priority::URGENT);
    let command = Work::OneShot {
        space: Some("worked".into()),
    };
    entry(&mut snapshot, "command", command);
    snapshot.entries[0].awaits = awaiting(&["target"]);
    entry(&mut snapshot, "job", spaceless_job(Tier::Checking));
    snapshot.entries[1].awaits.clear();
    entry(&mut snapshot, "seed", seed());
    for id in ["command", "job", "seed"] {
        in_repository(&mut snapshot, id, "a");
    }

    assert_eq!(order(&snapshot), ["seed", "command", "job"]);
    let rank = rank_of(&snapshot, "seed");
    assert_eq!(rank.priority, Priority::URGENT);
    assert_eq!(rank.tier, Tier::Started);
    assert_eq!(rank.last, None);
}

/// Warmings `generated`, `target` and `tools`, of which each waits for the
/// next, with those only speculation asks for last.
fn nested_warmings(snapshot: &mut Snapshot) {
    for (cache, needs) in [
        ("generated", &["target"][..]),
        ("target", &["tools"]),
        ("tools", &[]),
    ] {
        entry(snapshot, cache, warming(cache));
        snapshot.entries.last_mut().unwrap().awaits = awaiting(needs);
        in_repository(snapshot, cache, "a");
    }
}

#[test]
fn a_seed_build_passes_its_place_to_the_ones_it_waits_for() {
    let mut snapshot = snapshot();
    nested_warmings(&mut snapshot);
    entry(&mut snapshot, "other", spaceless_job(Tier::Checking));
    in_repository(&mut snapshot, "other", "b");
    entry(&mut snapshot, "job", spaceless_job(Tier::Checking));
    snapshot.entries.last_mut().unwrap().awaits = awaiting(&["generated"]);
    in_repository(&mut snapshot, "job", "a");

    assert_eq!(
        order(&snapshot),
        ["other", "tools", "target", "generated", "job"]
    );
    let from = |id| rank_of(&snapshot, id).tier_from;
    assert_eq!(from("generated"), inherited("job", Dependency::Serves));
    assert_eq!(from("target"), inherited("generated", Dependency::Serves));
    assert_eq!(from("tools"), inherited("target", Dependency::Serves));
    assert_eq!(rank_of(&snapshot, "tools").tier, Tier::Checking);
}

#[test]
fn a_seed_build_that_only_a_speculative_one_waits_for_stays_speculative() {
    let mut snapshot = snapshot();
    nested_warmings(&mut snapshot);
    entry(&mut snapshot, "job", spaceless_job(Tier::New));
    snapshot.entries.last_mut().unwrap().awaits.clear();
    in_repository(&mut snapshot, "job", "a");

    assert_eq!(order(&snapshot), ["job", "tools", "target", "generated"]);
    for id in ["tools", "target", "generated"] {
        assert_eq!(rank_of(&snapshot, id).last, Some(Last::SeedBuild));
    }
}

#[test]
fn an_earlier_consumer_places_a_seed_build_that_a_later_one_also_needs() {
    let mut snapshot = snapshot();
    nested_warmings(&mut snapshot);
    for (id, cache) in [("first", "target"), ("second", "generated")] {
        entry(&mut snapshot, id, spaceless_job(Tier::Checking));
        snapshot.entries.last_mut().unwrap().awaits = awaiting(&[cache]);
        in_repository(&mut snapshot, id, "a");
    }

    assert_eq!(
        order(&snapshot),
        ["tools", "target", "first", "generated", "second"]
    );
}

#[test]
fn seed_builds_that_wait_for_each_other_still_rank() {
    let mut snapshot = snapshot();
    for (cache, needs) in [("one", "two"), ("two", "one")] {
        entry(&mut snapshot, cache, warming(cache));
        snapshot.entries.last_mut().unwrap().awaits = awaiting(&[needs]);
        in_repository(&mut snapshot, cache, "a");
    }
    entry(&mut snapshot, "job", spaceless_job(Tier::New));
    snapshot.entries.last_mut().unwrap().awaits = awaiting(&["one"]);
    in_repository(&mut snapshot, "job", "a");

    assert_eq!(order(&snapshot), ["two", "one", "job"]);
}

#[test]
fn a_seed_build_is_needed_by_no_work_that_does_not_start_from_its_seed() {
    let mut snapshot = snapshot();
    entry(&mut snapshot, "seed", seed());
    space(&mut snapshot, "started", Tier::Started, 1);
    prioritize(&mut snapshot, "started", Priority::URGENT);
    entry(&mut snapshot, "restore", restore("started"));
    entry(&mut snapshot, "relaunch", launch(Some("started")));
    // A prepared workspace's worktree already took the seed.
    space(&mut snapshot, "prepared", Tier::New, 2);
    prioritize(&mut snapshot, "prepared", Priority::URGENT);
    entry(&mut snapshot, "prepared", launch(Some("prepared")));
    entry(&mut snapshot, "chat", launch(None));
    pooled(&mut snapshot, "pooled", 2, Some(Priority::URGENT));
    // Another machine may win a pooled job it is offered too.
    entry(&mut snapshot, "offered", spaceless_job(Tier::Checking));
    snapshot.entries.last_mut().unwrap().scarcity = 2;
    let ids = [
        "seed", "restore", "relaunch", "prepared", "chat", "pooled", "offered",
    ];
    for id in ids {
        in_repository(&mut snapshot, id, "a");
    }
    entry(&mut snapshot, "other", spaceless_job(Tier::Checking));
    in_repository(&mut snapshot, "other", "b");
    assert_eq!(order(&snapshot).last().map(String::as_str), Some("seed"));
    assert_eq!(rank_of(&snapshot, "seed").last, Some(Last::SeedBuild));
}

#[test]
fn seed_builds_go_in_the_order_they_arrived() {
    let mut snapshot = snapshot();
    entry(&mut snapshot, "earlier", seed());
    entry(&mut snapshot, "later", seed());
    entry(&mut snapshot, "job", spaceless_job(Tier::New));
    for id in ["earlier", "later", "job"] {
        in_repository(&mut snapshot, id, "a");
    }
    // An earlier queued time orders no seed build.
    snapshot.entries[1].queued_at = at(NOW - 3 * 3600);
    assert_eq!(order(&snapshot), ["earlier", "later", "job"]);
}

#[test]
fn an_entry_keeps_its_tier_before_it_took_rank_from_other_work_beside_its_rank() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "fresh", Tier::New, 1);
    space(&mut snapshot, "reviewed", Tier::Finishing, 2);
    entry(&mut snapshot, "awaited", launch(Some("fresh")));
    edge(&mut snapshot, "reviewed", "fresh", Dependency::Blocked);
    let job = Work::Job {
        run: None,
        tier: Tier::Conflicting,
        spaces: vec!["reviewed".into()],
        default_branch: false,
    };
    entry(&mut snapshot, "conflicting", job);

    let bases: Vec<(String, Tier, Tier)> = (Ranking.rank(&snapshot).into_iter())
        .map(|ranked| (ranked.id.to_string(), ranked.rank.tier, ranked.base))
        .collect();
    assert_eq!(
        bases,
        [
            ("awaited".into(), Tier::Finishing, Tier::New),
            ("conflicting".into(), Tier::Conflicting, Tier::Conflicting),
        ]
    );
}

/// A pooled start's entry: a launch of a space no machine records yet,
/// which `scarcity` machines could start, queued with `priority`.
fn pooled(snapshot: &mut Snapshot, id: &str, scarcity: u32, priority: Option<Priority>) {
    entry(snapshot, id, launch(Some(id)));
    let pooled = snapshot.entries.last_mut().unwrap();
    pooled.scarcity = scarcity;
    pooled.priority = priority;
}

#[test]
fn within_a_priority_work_fewer_machines_could_start_goes_first() {
    let mut snapshot = snapshot();
    pooled(&mut snapshot, "anywhere", 3, None);
    pooled(&mut snapshot, "two", 2, None);
    entry(&mut snapshot, "own", launch(None));
    assert_eq!(order(&snapshot), ["own", "two", "anywhere"]);
}

#[test]
fn scarcity_goes_before_the_tier() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "worked", Tier::Finishing, 1);
    entry(&mut snapshot, "worked", restore("worked"));
    snapshot.entries[0].scarcity = 2;
    pooled(&mut snapshot, "only-here", PINNED, None);
    assert_eq!(order(&snapshot), ["only-here", "worked"]);
}

#[test]
fn priority_goes_before_scarcity() {
    let mut snapshot = snapshot();
    space(&mut snapshot, "worked", Tier::Started, 1);
    entry(&mut snapshot, "worked", restore("worked"));
    pooled(&mut snapshot, "urgent", 4, Some(Priority::URGENT));
    assert_eq!(order(&snapshot), ["urgent", "worked"]);
}

#[test]
fn equal_scarcity_leaves_the_usual_order() {
    let mut snapshot = snapshot();
    pooled(&mut snapshot, "new", PINNED, None);
    space(&mut snapshot, "worked", Tier::Started, 1);
    entry(&mut snapshot, "worked", restore("worked"));
    assert_eq!(order(&snapshot), ["worked", "new"]);
}

/// Waiting work a property generates, in a repository `repository` of two.
#[derive(Debug, Clone)]
enum Waiting {
    Seed {
        repository: bool,
    },
    Job {
        repository: bool,
        tier: Tier,
    },
    Launch {
        repository: bool,
        awaits_seed: bool,
        priority: Priority,
    },
    Chat {
        repository: bool,
    },
    Restore {
        repository: bool,
        priority: Priority,
    },
}

impl Waiting {
    fn repository(&self) -> &'static str {
        let (Self::Seed { repository }
        | Self::Job { repository, .. }
        | Self::Launch { repository, .. }
        | Self::Chat { repository }
        | Self::Restore { repository, .. }) = self;
        if *repository { "a" } else { "b" }
    }

    fn needs_seed_of(&self, repository: &str) -> bool {
        let starts = matches!(
            self,
            Self::Job { .. }
                | Self::Launch {
                    awaits_seed: true,
                    ..
                }
        );
        starts && self.repository() == repository
    }
}

fn waiting_work() -> impl proptest::strategy::Strategy<Value = Waiting> {
    use proptest::{prelude::*, sample::select};
    let tiers = select(vec![Tier::Conflicting, Tier::New, Tier::Checking]);
    let priorities = select(vec![Priority::LOW, Priority::NORMAL, Priority::URGENT]);
    prop_oneof![
        any::<bool>().prop_map(|repository| Waiting::Seed { repository }),
        (any::<bool>(), tiers).prop_map(|(repository, tier)| Waiting::Job { repository, tier }),
        (any::<bool>(), any::<bool>(), priorities.clone()).prop_map(
            |(repository, awaits_seed, priority)| Waiting::Launch {
                repository,
                awaits_seed,
                priority,
            }
        ),
        any::<bool>().prop_map(|repository| Waiting::Chat { repository }),
        (any::<bool>(), priorities).prop_map(|(repository, priority)| Waiting::Restore {
            repository,
            priority
        }),
    ]
}

fn generated(waiting: &[(usize, Waiting)], seeds: bool) -> Snapshot {
    let mut snapshot = snapshot();
    for (at, work) in waiting {
        let id = format!("e{at}");
        let spaced = |snapshot: &mut Snapshot, tier, priority, awaits_seed| {
            space(snapshot, &id, tier, *at as i64);
            let space = snapshot
                .spaces
                .get_mut(&SpaceId::from(id.as_str()))
                .unwrap();
            (space.priority, space.awaits_seed) = (Some(priority), awaits_seed);
        };
        match work {
            Waiting::Seed { .. } if !seeds => continue,
            Waiting::Seed { .. } => entry(&mut snapshot, &id, seed()),
            Waiting::Job { tier, .. } => entry(&mut snapshot, &id, spaceless_job(*tier)),
            Waiting::Launch {
                awaits_seed,
                priority,
                ..
            } => {
                spaced(&mut snapshot, Tier::New, *priority, *awaits_seed);
                entry(&mut snapshot, &id, launch(Some(&id)));
            }
            Waiting::Chat { .. } => entry(&mut snapshot, &id, launch(None)),
            Waiting::Restore { priority, .. } => {
                spaced(&mut snapshot, Tier::Started, *priority, false);
                entry(&mut snapshot, &id, restore(&id));
            }
        }
        in_repository(&mut snapshot, &id, work.repository());
    }
    snapshot
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn each_seed_build_goes_just_ahead_of_its_first_consumer_or_last(
        work in proptest::collection::vec(waiting_work(), 0..10),
    ) {
        let waiting: Vec<(usize, Waiting)> = work.into_iter().enumerate().collect();
        let ranked = order(&generated(&waiting, true));
        let without = order(&generated(&waiting, false));
        let of = |id: &str| &waiting[id[1..].parse::<usize>().unwrap()].1;
        let is_seed = |id: &&String| matches!(of(id), Waiting::Seed { .. });

        let mut all = ranked.clone();
        all.sort();
        let mut expected: Vec<String> = (0..waiting.len()).map(|at| format!("e{at}")).collect();
        expected.sort();
        proptest::prop_assert_eq!(all, expected);
        let others: Vec<String> = ranked.iter().filter(|id| !is_seed(id)).cloned().collect();
        proptest::prop_assert_eq!(&others, &without);

        let mut last_seed_before: Option<(Option<&String>, usize)> = None;
        for (at, id) in ranked.iter().enumerate() {
            if !is_seed(&id) {
                continue;
            }
            let next = ranked[at..].iter().find(|id| !is_seed(id));
            let repository = of(id).repository();
            let consumer = without.iter().find(|other| of(other).needs_seed_of(repository));
            proptest::prop_assert_eq!(next, consumer, "{} in {:?}", id, ranked);
            let arrival: usize = id[1..].parse().unwrap();
            if let Some((previous_next, previous)) = last_seed_before
                && previous_next == next
            {
                proptest::prop_assert!(previous < arrival, "{:?}", ranked);
            }
            last_seed_before = Some((next, arrival));
        }
    }
}

mod command_waits;
