use super::*;
use std::time::Duration;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn agent(execution: &str, space: &str) -> RunningAgent {
    RunningAgent {
        execution: execution.into(),
        space: space.into(),
        light: false,
        running_for: Duration::from_secs(100),
        interacted_at: None,
        idle_since: None,
        memory_bytes: None,
    }
}

/// An agent that uses `memory` MiB itself.
fn using(execution: &str, space: &str, memory: u64) -> RunningAgent {
    RunningAgent {
        memory_bytes: Some(memory << 20),
        ..agent(execution, space)
    }
}

/// `running` in stop order, its spaces ranked by `ranked`, first to start
/// first, all at the default priority and tier.
fn order(running: &Running, ranked: &[&str]) -> Vec<String> {
    let ranked: Vec<RankedSpace> = (ranked.iter())
        .map(|&space| ranked_space(space, Priority::default(), Tier::New))
        .collect();
    names(StopOrder::new(running, &ranked).stops().iter())
}

fn ranked_space(space: &str, priority: Priority, tier: Tier) -> RankedSpace {
    RankedSpace {
        space: space.into(),
        priority,
        tier,
    }
}

fn run(id: &str, space: Option<&str>, seconds: u64) -> RunningRun {
    RunningRun {
        id: id.into(),
        space: space.map(Into::into),
        running_for: Duration::from_secs(seconds),
        paused: false,
    }
}

fn job(space: &str, started: i64) -> RunningJob {
    RunningJob {
        space: space.into(),
        started: at(started),
    }
}

fn demo(execution: &str, space: &str) -> RunningDemo {
    RunningDemo {
        execution: execution.into(),
        space: space.into(),
        started: at(5),
    }
}

fn names<'a>(stops: impl Iterator<Item = &'a Stop>) -> Vec<String> {
    stops
        .map(|stop| match &stop.work {
            Work::Job => format!("job {}", stop.space.as_ref().unwrap()),
            Work::Run(id) => format!("run {id}"),
            Work::Demo(execution) => format!("demo {execution}"),
            Work::Agent { execution, .. } => execution.to_string(),
        })
        .collect()
}

#[test]
fn work_of_one_rank_goes_idle_agents_then_paused_commands_then_commands_demos_and_working_agents() {
    let mut idle = agent("idle", "w");
    idle.idle_since = Some(at(3));
    let mut paused = run("paused", Some("w"), 30);
    paused.paused = true;
    let running = Running {
        runs: vec![
            run("test", Some("w"), 300),
            paused,
            run("build", Some("w"), 60),
        ],
        demos: vec![demo("web", "w")],
        agents: vec![agent("working", "v"), idle],
        ..Running::default()
    };
    assert_eq!(
        order(&running, &["w", "v"]),
        [
            "idle",
            "run paused",
            "run build",
            "run test",
            "demo web",
            "working"
        ]
    );
}

#[test]
fn the_lowest_rank_goes_first_whatever_its_kind() {
    let running = Running {
        runs: vec![run("urgent build", Some("urgent"), 60)],
        demos: vec![demo("finishing web", "finishing")],
        agents: vec![agent("low", "low"), agent("normal", "normal")],
        ..Running::default()
    };
    let ranked = [
        ranked_space("urgent", Priority::URGENT, Tier::New),
        ranked_space("finishing", Priority::NORMAL, Tier::Finishing),
        ranked_space("normal", Priority::NORMAL, Tier::New),
        ranked_space("low", Priority::LOW, Tier::Finishing),
    ];
    assert_eq!(
        names(StopOrder::new(&running, &ranked).stops().iter()),
        ["low", "normal", "demo finishing web", "run urgent build"]
    );
}

#[test]
fn seed_builds_go_after_the_rest_but_before_jobs() {
    let running = Running {
        jobs: vec![job("ci", 10)],
        runs: vec![run("seed", None, 20), run("build", Some("w"), 60)],
        agents: vec![agent("a", "w")],
        ..Running::default()
    };
    assert_eq!(
        order(&running, &["w"]),
        ["run build", "a", "run seed", "job ci"]
    );
}

#[test]
fn ci_jobs_go_last_newest_first() {
    let running = Running {
        jobs: vec![job("old", 10), job("new", 20)],
        demos: vec![demo("web", "w")],
        agents: vec![agent("a", "w")],
        ..Running::default()
    };
    assert_eq!(
        order(&running, &[]),
        ["demo web", "a", "job new", "job old"]
    );
}

#[test]
fn an_agent_goes_after_every_agent_below_it_light_ones_included() {
    let mut coordinator = agent("coordinator", "top");
    // It costs the least on its own: never interacted with and idle.
    coordinator.idle_since = Some(at(1));
    let mut child = agent("child", "middle");
    child.light = true;
    child.interacted_at = Some(at(50));
    let mut grandchild = agent("grandchild", "bottom");
    grandchild.interacted_at = Some(at(60));
    let running = Running {
        agents: vec![coordinator, child, grandchild, agent("other", "elsewhere")],
        parents: HashMap::from([
            ("middle".into(), "top".into()),
            ("bottom".into(), "middle".into()),
        ]),
        ..Running::default()
    };
    assert_eq!(
        order(&running, &[]),
        ["other", "grandchild", "child", "coordinator"]
    );
}

#[test]
fn among_agents_of_one_rank_idle_goes_first_then_heavy_then_the_queues_keys() {
    let mut light = agent("light", "l");
    light.light = true;
    let mut interacted = agent("interacted", "i");
    interacted.interacted_at = Some(at(5));
    let mut idle = agent("idle", "d");
    idle.idle_since = Some(at(3));
    let ranked_first = agent("ranked first", "first");
    let ranked_last = agent("ranked last", "last");
    let running = Running {
        agents: vec![light, interacted, ranked_first, idle, ranked_last],
        ..Running::default()
    };
    assert_eq!(
        order(&running, &["first", "last", "l", "i", "d"]),
        ["idle", "ranked last", "ranked first", "interacted", "light"]
    );
}

#[test]
fn among_agents_the_user_left_alike_the_heaviest_goes_before_the_queues_keys() {
    let mut interacted = using("interacted", "i", 4096);
    interacted.interacted_at = Some(at(5));
    let running = Running {
        agents: vec![
            interacted,
            agent("unsampled", "u"),
            using("small", "s", 100),
            using("large", "l", 900),
        ],
        ..Running::default()
    };
    // Without readings "unsampled" would go first, as the queue starts its
    // space last.
    assert_eq!(
        order(&running, &["l", "s", "u", "i"]),
        ["large", "small", "unsampled", "interacted"]
    );
}

#[test]
fn an_agent_counts_the_memory_of_the_running_agents_below_it() {
    // Idle, so it stops first and leaves its coordinator free to go.
    let mut child = using("child", "middle", 600);
    child.idle_since = Some(at(1));
    let running = Running {
        agents: vec![
            using("other", "elsewhere", 500),
            using("coordinator", "top", 100),
            child,
        ],
        parents: HashMap::from([("middle".into(), "top".into())]),
        ..Running::default()
    };
    // Stopping the coordinator frees its child's 600 MiB too.
    assert_eq!(order(&running, &[]), ["child", "coordinator", "other"]);
}

#[test]
fn within_a_space_the_one_idle_longest_goes_first_else_the_newest() {
    let mut idle_long = agent("idle long", "s");
    idle_long.idle_since = Some(at(1));
    let mut idle_short = agent("idle short", "s");
    idle_short.idle_since = Some(at(9));
    let mut old = agent("old", "s");
    old.running_for = Duration::from_millis(1500);
    let mut new = agent("new", "s");
    // Started within the same second.
    new.running_for = Duration::from_millis(1200);
    let running = Running {
        agents: vec![idle_short, old, idle_long, new],
        ..Running::default()
    };
    assert_eq!(
        order(&running, &["s"]),
        ["idle long", "idle short", "new", "old"]
    );
}

#[test]
fn stopping_an_agent_stops_the_agents_below_it_first() {
    let running = Running {
        jobs: vec![job("job", 1)],
        agents: vec![
            agent("coordinator", "top"),
            agent("child", "middle"),
            agent("grandchild", "bottom"),
            agent("other", "elsewhere"),
        ],
        parents: HashMap::from([
            ("middle".into(), "top".into()),
            ("bottom".into(), "middle".into()),
        ]),
        ..Running::default()
    };
    let order = StopOrder::new(&running, &[]);
    let coordinator = order
        .stops()
        .iter()
        .find(|stop| stop.agent().is_some_and(|id| id.as_str() == "coordinator"))
        .unwrap();
    assert_eq!(
        names(order.with_agents_below(coordinator).into_iter()),
        ["grandchild", "child", "coordinator"]
    );
    let job = order.stops().last().unwrap();
    assert_eq!(names(order.with_agents_below(job).into_iter()), ["job job"]);
}

#[test]
fn a_cycle_in_the_tree_leaves_no_agent_out() {
    let running = Running {
        agents: vec![agent("a", "a"), agent("b", "b")],
        parents: HashMap::from([("a".into(), "b".into()), ("b".into(), "a".into())]),
        ..Running::default()
    };
    assert_eq!(order(&running, &[]).len(), 2);
}

#[test]
fn no_agent_above_an_unreachable_one_is_in_the_order() {
    let running = Running {
        agents: vec![
            agent("coordinator", "top"),
            agent("child", "middle"),
            agent("other", "elsewhere"),
        ],
        parents: HashMap::from([
            ("middle".into(), "top".into()),
            ("bottom".into(), "middle".into()),
        ]),
        unreachable: HashSet::from(["bottom".into()]),
        ..Running::default()
    };
    assert_eq!(order(&running, &[]), ["other"]);
}

#[test]
fn commands_and_demos_of_one_rank_go_newest_first_across_spaces() {
    let older_demo = RunningDemo {
        started: at(1),
        ..demo("older demo", "first")
    };
    let running = Running {
        runs: vec![
            run("older", Some("last"), 300),
            run("newer", Some("first"), 60),
        ],
        demos: vec![older_demo, demo("newer demo", "last")],
        ..Running::default()
    };
    assert_eq!(
        order(&running, &["first", "last"]),
        [
            "run newer",
            "run older",
            "demo newer demo",
            "demo older demo"
        ]
    );
}
