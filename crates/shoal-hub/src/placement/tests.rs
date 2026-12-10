use std::collections::BTreeMap;

use shoal_protocol::{
    hub::{
        Member,
        availability::{Availability, AvailabilityReason, Classified},
        directory::Report,
        placement::{Decision, Placing, Unanswered},
    },
    placement::{
        Placed, Placement, Reason,
        snapshot::{
            AgentStart, Capacity, Demand, Lifetime, Machine, Registered, Request, Snapshot,
        },
        speeds::Medians,
    },
};
use shoal_schedule::placement::{Balanced, Placer};

use super::{among, logged, placed_machines, with_exclusive};

const ORIGIN: &str = "example.com/owner/repo";

/// A start from the laptop in a repository only it has, which the server,
/// connected too, lacks.
fn snapshot() -> Snapshot {
    let machine = |id: &str| Machine {
        id: id.into(),
        name: id.into(),
        always_on: true,
        capacity: Some(Capacity {
            launches: crate::stand_in::launching(&["claude"]),
            ..Capacity::default()
        }),
        speed: None,
        exclusive: Default::default(),
    };
    Snapshot {
        request: Request {
            origin: Some(ORIGIN.into()),
            base: None,
            agent: Some(AgentStart {
                agent: Some("claude".into()),
                mode: Some("worker".into()),
                ..AgentStart::default()
            }),
            lifetime: Lifetime::Lasting,
            caller: "laptop".into(),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
            caller_only: Vec::new(),
        },
        machines: vec![machine("laptop"), machine("server")],
    }
}

/// The decision of `placing`, which sends its start to a machine.
fn on_machine(placing: Option<Placing>) -> Decision {
    match placing {
        Some(Placing::Machine(decision)) => decision,
        placing => panic!("placed nowhere or in the pool: {placing:?}"),
    }
}

/// Where a hub whose `config` sets its placement places a heavy start its
/// own machine, which has room, makes, by whether it is `poolable`.
async fn placed_heavy(config: &str, poolable: bool) -> Option<Placing> {
    let room = Capacity {
        heavy_free: 2,
        ..own_capacity()
    };
    placed_heavy_with(config, room, poolable).await
}

/// What the hub's own machine reports in these tests, without heavy room.
fn own_capacity() -> Capacity {
    Capacity {
        launches: crate::stand_in::launching(&["claude"]),
        light_free: true,
        ..Capacity::default()
    }
}

/// Where a hub whose `config` sets its placement places a heavy start its
/// own machine, which reports `capacity`, makes, by whether it is
/// `poolable`.
async fn placed_heavy_with(config: &str, capacity: Capacity, poolable: bool) -> Option<Placing> {
    use shoal_core::config::Config;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::from_toml(config).unwrap()).await;
    let own = hub.own_member().await.unwrap();
    let link = (&own, hub.links.token(&own));
    (hub.capacities).keep(link, &Report::Whole(Vec::new()), Some(capacity), None);
    let request = Request {
        caller: own,
        ..snapshot().request
    };
    hub.place_for(&StandIn::default(), request, poolable)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_poolable_heavy_start_waits_in_the_pool_while_a_machine_has_room() {
    let placing = placed_heavy("", true).await;
    assert!(matches!(placing, Some(Placing::Pool(_))), "{placing:?}");
}

#[tokio::test]
async fn a_start_that_cannot_pool_goes_to_a_machine() {
    on_machine(placed_heavy("", false).await);
}

#[tokio::test]
async fn a_heavy_start_goes_to_no_machine_that_runs_no_heavy_agents() {
    let none = Capacity {
        max_heavy_agents: Some(0),
        ..own_capacity()
    };
    // A handed-over space places so, and the hub keeps it.
    let placing = placed_heavy_with("", none, false).await;
    assert_eq!(placing, None);
}

#[tokio::test]
async fn a_poolable_start_goes_to_its_callers_machine_under_the_local_policy() {
    let local = "[machine.hub]\nplacement = \"local\"\n";
    on_machine(placed_heavy(local, true).await);
}

fn on(machine: &str) -> Placement {
    Placement {
        ranked: vec![Placed {
            machine: machine.into(),
            reason: Reason::Local,
        }],
        skipped: Vec::new(),
    }
}

#[test]
fn a_placer_chooses_only_a_connected_machine_the_start_can_go_to() {
    let snapshot = snapshot();
    assert_eq!(among(on("laptop"), &snapshot), Ok(on("laptop")));
    // The server would have to clone the repository.
    assert_eq!(among(on("server"), &snapshot), Err(Unanswered::Failed));
    assert_eq!(among(on("gone"), &snapshot), Err(Unanswered::Failed));
    assert_eq!(
        among(Placement::default(), &snapshot),
        Err(Unanswered::Failed)
    );
}

#[tokio::test(start_paused = true)]
async fn the_registered_placer_decides_under_the_external_policy() {
    use shoal_core::config::Config;
    use shoal_protocol::placement::Policy;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let config = Config::from_toml("[machine.hub]\nplacement = \"external\"\n").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let own = hub.own_member().await.unwrap();
    stand_in::describe(&hub, &own, &["claude"]);
    let mut request = snapshot().request;
    request.caller = own.clone();
    let mut registration = hub.placers.register();
    let answering = async {
        let asked = registration.asked.recv().await.unwrap();
        assert!(hub.placers.answer(asked.number, on(own.as_str())));
    };
    let daemon = StandIn::default();
    let (placing, ()) = tokio::join!(hub.place_for(&daemon, request, false), answering);
    let decision = on_machine(placing.unwrap());
    assert_eq!(decision.machine, own);
    assert_eq!(decision.policy, Policy::External);
    assert_eq!(decision.unanswered, None);
}

#[tokio::test(start_paused = true)]
async fn a_placement_waits_briefly_for_a_machine_to_describe_itself() {
    use shoal_core::config::Config;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let mut request = snapshot().request;
    request.caller = own.clone();
    let daemon = StandIn::default();
    let reporting = async {
        tokio::time::sleep(super::DESCRIBED_WITHIN / 2).await;
        stand_in::describe(&hub, &own, &["claude"]);
    };
    let (placing, ()) = tokio::join!(hub.place_for(&daemon, request.clone(), false), reporting);
    assert_eq!(on_machine(placing.unwrap()).machine, own);
}

#[tokio::test(start_paused = true)]
async fn a_placement_skips_a_machine_that_does_not_describe_itself_in_time() {
    use shoal_core::config::Config;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let mut request = snapshot().request;
    request.caller = own.clone();
    let started = tokio::time::Instant::now();
    let placing = hub.place_for(&StandIn::default(), request, false).await;
    assert!(placing.unwrap().is_none());
    assert_eq!(started.elapsed(), super::DESCRIBED_WITHIN);
}

#[test]
fn the_log_names_where_a_start_goes_and_each_machine_it_skips() {
    use shoal_protocol::placement::{Policy, Skipped, SkippedBy};

    let snapshot = snapshot();
    let placement = Placement {
        skipped: vec![Skipped {
            machine: "server".into(),
            why: SkippedBy::NoAgent,
        }],
        ..on("laptop")
    };
    let line = logged(&snapshot.request, &placement, Policy::Balanced, &[]);
    assert!(line.contains("goes to machine laptop (Local)"), "{line}");
    // A machine without the start's agent names the tool it lacks.
    assert!(
        line.contains("skipped: server (no_agent: cannot launch agent claude"),
        "{line}"
    );
    let line = logged(&snapshot.request, &Placement::default(), Policy::Local, &[]);
    assert!(line.contains("goes to no machine"), "{line}");
}

#[tokio::test]
async fn a_machine_whose_link_opened_again_is_undescribed_until_it_reports_there() {
    use shoal_core::config::Config;

    use crate::stand_in;

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let desk = shoal_ids::member_ids::MemberId::from("desk".to_owned());
    let first = hub.links.register(&desk, "desk").unwrap();
    stand_in::describe(&hub, &desk, &["claude"]);
    assert!(hub.capacities.of(&desk, hub.links.token(&desk)).is_some());
    // The same installation opens a new link, which replaces the first.
    let _second = hub.links.register(&desk, "desk").unwrap();
    drop(first);
    assert!(hub.capacities.of(&desk, hub.links.token(&desk)).is_none());
}

#[tokio::test]
async fn the_hub_keeps_why_a_machine_is_undescribed_until_a_report_with_its_capacity() {
    use shoal_core::config::Config;
    use shoal_protocol::hub::placement::{Unreportable, Unreported};

    use crate::stand_in;

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let desk = shoal_ids::member_ids::MemberId::from("desk".to_owned());
    let _link = hub.links.register(&desk, "desk").unwrap();
    let on_link = (&desk, hub.links.token(&desk));
    let error = anyhow::anyhow!("approval request 8.1 has an invalid record");
    let unreported = Unreported::new(Unreportable::Report, &error);
    hub.capacities.keep_unreported(on_link, unreported.clone());
    let listed = |hub: &crate::Hub| {
        let mut members = vec![member("desk")];
        hub.with_capacity(&mut members);
        members.remove(0).unreported
    };
    // A report that carries no capacity leaves the machine undescribed.
    (hub.capacities).keep(on_link, &Report::Whole(Vec::new()), None, None);
    assert_eq!(listed(&hub), Some(unreported));
    stand_in::describe(&hub, &desk, &["claude"]);
    assert_eq!(listed(&hub), None);
}

/// A connected `always_on` machine named `id`, with room for a heavy agent
/// and the repository `snapshot` starts in.
fn member(id: &str) -> Member {
    Member {
        connected: true,
        availability: Some(Classified {
            availability: Availability::AlwaysOn,
            reason: AvailabilityReason::Set,
        }),
        ..Member::unlisted(id.into())
    }
}

/// The medians of the repository `snapshot` starts in, whose build ran
/// for `seconds`.
fn build_medians(seconds: u64) -> Medians {
    let runs = BTreeMap::from([(r#"ci_job ["ci.yml","build"]"#.to_owned(), seconds)]);
    Medians(BTreeMap::from([(ORIGIN.to_owned(), runs)]))
}

#[tokio::test]
async fn a_heavy_start_goes_to_the_machine_faster_at_its_repository_and_a_light_one_to_the_slower()
{
    use shoal_core::config::Config;

    use crate::stand_in;

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let capacity = Capacity {
        repositories: vec![Registered {
            origin: ORIGIN.into(),
            launches: stand_in::launching(&["claude"]),
            ..Registered::default()
        }],
        launches: stand_in::launching(&["claude"]),
        heavy_free: 1,
        light_free: true,
        memory_free: Some(1 << 30),
        ..Capacity::default()
    };
    let mut members = vec![member("fast"), member("slow")];
    for (member, seconds) in members.iter().zip([300, 600]) {
        let whole = Report::Whole(Vec::new());
        let medians = Some(build_medians(seconds));
        let reported = (&member.id, None);
        (hub.capacities).keep(reported, &whole, Some(capacity.clone()), medians);
    }
    hub.with_capacity(&mut members);
    assert_eq!(
        members[0].speeds,
        BTreeMap::from([(ORIGIN.to_owned(), 200)])
    );
    let chosen = |heavy| {
        let mut request = snapshot().request;
        let mode = if heavy { "worker" } else { "plan" };
        (request.agent.iter_mut()).for_each(|start| start.mode = Some(mode.into()));
        let machines = placed_machines(members.iter(), request.origin.as_deref());
        let placement = Balanced.place(&Snapshot { request, machines });
        placement.chosen().map(|placed| placed.machine.to_string())
    };
    assert_eq!(chosen(true).as_deref(), Some("fast"));
    assert_eq!(chosen(false).as_deref(), Some("slow"));
}

/// A connected machine `id` of `availability` that registers `repositories`,
/// each kept busy for a minute.
fn serving(id: &str, availability: Availability, repositories: &[&str]) -> Member {
    let busy = Demand {
        busy_seconds: 60,
        heavy_waiting: 0,
    };
    Member {
        connected: true,
        availability: Some(Classified {
            availability,
            reason: AvailabilityReason::Set,
        }),
        capacity: Some(Capacity {
            repositories: (repositories.iter())
                .map(|origin| Registered {
                    origin: origin.to_string(),
                    demand: busy,
                    ..Registered::default()
                })
                .collect(),
            ..Capacity::default()
        }),
        ..Member::unlisted(id.to_owned().into())
    }
}

#[test]
fn only_other_always_on_machines_share_a_machine_s_repositories() {
    let mut members = [
        serving("mac", Availability::AlwaysOn, &["app", "lib"]),
        serving("linux", Availability::AlwaysOn, &["lib"]),
        serving("laptop", Availability::Intermittent, &["app", "web"]),
    ];
    with_exclusive(&mut members);
    let exclusive: Vec<(Vec<String>, u64)> = (members.iter())
        .map(|member| {
            let exclusive = member.exclusive.clone().unwrap();
            (exclusive.repositories, exclusive.demand.busy_seconds)
        })
        .collect();
    assert_eq!(
        exclusive,
        [
            (vec!["app".to_owned()], 60),
            (vec![], 0),
            (vec!["web".to_owned()], 60),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_start_goes_to_the_one_machine_where_its_label_selects_a_mode() {
    use shoal_protocol::placement::snapshot::{Mode, Weight};

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = crate::packages::tests::hub(&root, "", &["laptop", "desk"]).await;
    // Neither machine has a heavy slot free, so only a light start has room.
    let review = Mode {
        name: "review".into(),
        worktree: false,
        branch: true,
        repository: true,
        label: Some("review".into()),
        weight: Weight::Light,
    };
    let mut links = Vec::new();
    for (id, modes) in [("laptop", vec![]), ("desk", vec![review])] {
        let member = shoal_ids::member_ids::MemberId::from(id.to_owned());
        links.push(hub.links.register(&member, id).unwrap());
        let mut launches = stand_in::launching(&["claude"]);
        launches.modes.extend(modes);
        let capacity = Capacity {
            repositories: vec![Registered {
                origin: ORIGIN.into(),
                launches,
                ..Registered::default()
            }],
            light_free: true,
            ..Capacity::default()
        };
        let link = (&member, hub.links.token(&member));
        (hub.capacities).keep(link, &Report::Whole(Vec::new()), Some(capacity), None);
    }
    let request = Request {
        agent: Some(AgentStart {
            agent: Some("claude".into()),
            labels: vec!["review".into(), "area/cli".into()],
            ..AgentStart::default()
        }),
        lifetime: Lifetime::Disposable,
        ..snapshot().request
    };
    let placing = hub.place_for(&StandIn::default(), request, false).await;
    assert_eq!(on_machine(placing.unwrap()).machine, "desk");
}
