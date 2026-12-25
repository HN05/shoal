use serde_json::json;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::repository::OriginKey;
use shoal_protocol::{
    hub::{
        Member,
        directory::{Directory, Resumable},
        pool::{JobKey, PoolEntry, PooledTask, PooledWork},
        routing::{Vouched, VouchedSpace},
    },
    model::ResumeOutcome,
    protocol::{
        AgentMethod, Body, Operation, QueueMethod, RemovalMethod, SpaceChange, SpaceMethod,
    },
    space_names::SpaceSelector,
    test_support::pooled_task,
};
use shoal_store::Write;

use super::{Command, Removed, command, ensure_reached};
use crate::{
    pool::{
        jobs::records::{self as jobs, PooledJob},
        records::{claim, entries, keep_job, put},
    },
    time::UnixTime,
};

pub(in crate::pool) fn answer(
    tx: &Write<'_>,
    hub: &Member,
    space: &SpaceId,
    command: Command,
) -> anyhow::Result<Body> {
    let links = crate::stand_in::links::NoPooledIssues;
    super::answer(tx, (hub, &links), space, command).map(|(body, _)| body)
}

pub(in crate::pool) fn hub() -> Member {
    serde_json::from_value(json!({
        "id": "desk", "number": 1, "kind": "machine", "name": "desk", "version": null,
        "joined_at": 1, "last_seen": null, "connected": true, "hub": true,
    }))
    .unwrap()
}

fn directory() -> Directory {
    serde_json::from_value(json!({
        "machines": [],
        "spaces": [{
            "machine": "desk", "id": "coordinator", "number": 1, "name": "coordinator",
            "kind": "chat", "status": "working", "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        }],
    }))
    .unwrap()
}

fn task() -> PooledTask {
    let mut task = pooled_task("pooled", 7, "laptop", (None, 10));
    task.parent = SpaceId::from("coordinator".to_owned());
    task
}

fn vouched(space: &str) -> Vouched {
    Vouched::Space(VouchedSpace {
        space: SpaceId::from(space.to_owned()),
        reads_every_space: false,
        controls_every_space: false,
        permissions: shoal_protocol::config::permissions::Permissions::of_mode(
            shoal_protocol::config::permissions::PermissionsConfig::KEY_DEFAULTS,
        ),
        granted: None,
        read_only: false,
        priority: shoal_protocol::priority::Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    })
}

fn entry() -> PoolEntry {
    PoolEntry {
        task: task(),
        pooled_at: UnixTime::from_seconds(10),
        grant: None,
        stopped: false,
    }
}

fn job() -> PooledTask {
    let mut task = pooled_task("job", 8, "laptop", (None, 10));
    task.parent = SpaceId::system();
    task.work = PooledWork::CiJob {
        job: serde_json::from_value(json!({
            "job": {"handle": "h1", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
            "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
            "space_ids": ["coordinator"],
        }))
        .unwrap(),
    };
    task
}

fn keep(tx: &shoal_store::Write<'_>, task: &PooledTask) {
    keep_job(tx, task, UnixTime::from_seconds(10)).unwrap();
    let key = JobKey {
        origin: OriginKey::of("forge.example/team/repo"),
        handle: "h1".into(),
    };
    let pooled = PooledJob {
        seen_in: shoal_protocol::hub::numbering::Revision::new(1),
        recorded_in: None,
        links: Default::default(),
    };
    jobs::add(tx, &task.space, &key, pooled);
}

fn remove() -> Command {
    Command::Remove {
        answer: Removed::Result,
        alone: true,
    }
}

#[test]
fn a_pooled_ci_job_takes_its_status_and_removal_but_no_rename() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    keep(&tx, &job());
    let space = &job().space;

    let renamed = answer(
        &tx,
        &hub(),
        space,
        Command::Set(SpaceChange::name("renamed".parse().unwrap())),
    );
    let message = format!("{:#}", renamed.err().unwrap());
    assert!(message.contains("task space"), "{message}");
    let prioritized = answer(
        &tx,
        &hub(),
        space,
        Command::Set(SpaceChange::priority(
            shoal_protocol::priority::Priority::URGENT,
        )),
    );
    assert!(prioritized.is_err(), "a CI job takes no priority");
    assert!(matches!(
        answer(&tx, &hub(), space, Command::Status),
        Ok(Body::ReportedStatus(_))
    ));

    let removed = answer(&tx, &hub(), space, remove()).unwrap();
    assert!(matches!(removed, Body::RemovalResult(result) if result.removed));
    assert!(entries(&tx.state()).is_empty());
    let gone = jobs::gone(
        &tx,
        &OriginKey::of("forge.example/team/repo"),
        UnixTime::from_seconds(20),
    );
    assert!(
        gone.contains("h1"),
        "the pool remembers the job it took out"
    );
}

#[test]
fn a_pooled_ci_job_a_machine_claimed_stays_on_removal() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    keep(&tx, &job());
    let laptop = MemberId::from("laptop".to_owned());
    claim(&tx, &job().space, &laptop, UnixTime::from_seconds(20)).unwrap();

    assert!(answer(&tx, &hub(), &job().space, remove()).is_err());
    assert_eq!(entries(&tx.state()).len(), 1);
}

#[test]
fn a_pooled_ci_job_is_reached_through_the_spaces_its_run_is_for() {
    let space = SpaceSelector::Number(8.into());
    let entry = PoolEntry {
        task: job(),
        pooled_at: UnixTime::from_seconds(10),
        grant: None,
        stopped: false,
    };
    let reached = |caller: &Vouched| ensure_reached(&directory(), &entry, caller, &space);
    assert!(matches!(reached(&vouched("coordinator")), Ok(None)));
    assert!(reached(&vouched("stranger")).is_err());
}

#[test]
fn a_space_above_a_pooled_space_reaches_it_and_another_does_not() {
    let space = SpaceSelector::Number(7.into());
    let reached = |caller: &Vouched| ensure_reached(&directory(), &entry(), caller, &space);
    assert!(matches!(reached(&vouched("coordinator")), Ok(None)));
    assert!(matches!(reached(&Vouched::User), Ok(None)));
    let refused = ensure_reached(&directory(), &entry(), &vouched("stranger"), &space);
    assert!(refused.is_err(), "a space outside its line reaches it not");
}

#[test]
fn a_command_a_pooled_space_cannot_take_is_refused_until_a_machine_records_it() {
    let space = SpaceSelector::Number(7.into());
    let enter = Operation::Space(SpaceMethod::EnterSpace {
        space: space.clone(),
    });
    let refusal = command(&enter, &space, &Vouched::User).err().unwrap();
    let message = format!("{refusal:#}");
    assert!(message.contains("waits in the hub's pool"), "{message}");
}

#[test]
fn a_scoped_caller_gives_a_pooled_space_at_most_its_own_priority() {
    use shoal_protocol::priority::Priority;
    let space = SpaceSelector::Number(7.into());
    let set = |priority| {
        Operation::Space(SpaceMethod::SetSpace {
            space: space.clone(),
            change: SpaceChange {
                name: Some("edited".into()),
                add_blocker: vec!["i5".into()],
                priority: Some(priority),
                ..Default::default()
            },
        })
    };
    let caller = vouched("coordinator");
    let refused = command(&set(Priority::URGENT), &space, &caller)
        .err()
        .unwrap();
    let message = format!("{refused:#}");
    assert!(message.contains("at most their own space's"), "{message}");
    let within = command(&set(Priority::NORMAL), &space, &caller);
    assert!(matches!(
        within,
        Ok(Command::Set(SpaceChange {
            priority: Some(Priority::NORMAL),
            ..
        }))
    ));
    let user = command(&set(Priority::URGENT), &space, &Vouched::User);
    assert!(matches!(
        user,
        Ok(Command::Set(SpaceChange {
            priority: Some(Priority::URGENT),
            ..
        }))
    ));
}

#[test]
fn a_caller_that_controls_every_space_gives_a_pooled_space_any_priority() {
    use shoal_protocol::priority::Priority;
    let space = SpaceSelector::Number(7.into());
    let set = Operation::Space(SpaceMethod::SetSpace {
        space: space.clone(),
        change: SpaceChange::priority(Priority::URGENT),
    });
    let Vouched::Space(mut master) = vouched("master") else {
        unreachable!()
    };
    master.controls_every_space = true;
    let given = command(&set, &space, &Vouched::Space(master));
    assert!(matches!(
        given,
        Ok(Command::Set(SpaceChange {
            priority: Some(Priority::URGENT),
            ..
        }))
    ));
}

#[test]
fn queue_cancel_takes_a_pooled_start_out_as_a_removal_does() {
    let space = SpaceSelector::Number(7.into());
    let cancel = Operation::Queue(QueueMethod::CancelPooled {
        space: space.clone(),
    });
    let command = command(&cancel, &space, &vouched("coordinator"));
    assert!(matches!(
        command,
        Ok(Command::Remove {
            answer: Removed::Started,
            alone: true
        })
    ));
}

#[test]
fn a_rename_changes_the_pooled_record_and_gives_the_name_before() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop", "server"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &MemberId::from("laptop".to_owned()),
        &task(),
        UnixTime::from_seconds(10),
    )
    .unwrap();
    let renamed = Command::Set(SpaceChange::name("renamed".parse().unwrap()));
    let Body::PooledSpace(answer) = answer(&tx, &hub(), &task().space, renamed).unwrap() else {
        panic!("a rename answers with the pooled space");
    };
    assert_eq!(answer.previous_name.unwrap().as_str(), "pooled");
    let entries = entries(&tx.state());
    assert_eq!(entries[0].task.name.as_str(), "renamed");
    let shoal_protocol::hub::pool::PooledWork::Start { launch, .. } = &entries[0].task.work else {
        panic!("the pooled task is a start");
    };
    assert_eq!(
        launch.name.as_ref().unwrap().as_str(),
        "renamed",
        "the claimer records it so"
    );
}

#[test]
fn a_removal_takes_the_start_out_of_the_pool_unless_a_machine_records_it() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop", "server"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    put(&tx, &laptop, &task(), UnixTime::from_seconds(10)).unwrap();
    let server = MemberId::from("server".to_owned());
    claim(&tx, &task().space, &server, UnixTime::from_seconds(20)).unwrap();
    let refused = answer(
        &tx,
        &hub(),
        &task().space,
        Command::Remove {
            answer: Removed::Started,
            alone: true,
        },
    );
    let message = format!("{:#}", refused.err().unwrap());
    assert!(message.contains("records it now"), "{message}");
    crate::pool::records::forget(&tx, &server).unwrap();
    let removed = answer(
        &tx,
        &hub(),
        &task().space,
        Command::Remove {
            answer: Removed::Result,
            alone: true,
        },
    )
    .unwrap();
    assert!(matches!(removed, Body::RemovalResult(result) if result.removed));
    assert!(entries(&tx.state()).is_empty());
}

#[test]
fn a_pooled_space_reports_its_status_as_the_pool_keeps_it() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop", "server"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &MemberId::from("laptop".to_owned()),
        &task(),
        UnixTime::from_seconds(10),
    )
    .unwrap();
    let Body::ReportedStatus(status) = answer(&tx, &hub(), &task().space, Command::Status).unwrap()
    else {
        panic!("a status answers as a reported status");
    };
    assert!(status.pooled && status.space.space.pooled);
    assert_eq!(status.space.space.number, 7);
}

#[test]
fn a_pooled_space_with_spaces_below_it_is_not_taken_out_alone() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop", "server"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &MemberId::from("laptop".to_owned()),
        &task(),
        UnixTime::from_seconds(10),
    )
    .unwrap();
    let removal = |alone| Command::Remove {
        answer: Removed::Result,
        alone,
    };
    let mut child = pooled_task("child", 8, "laptop", (None, 10));
    child.parent = task().space;
    put(
        &tx,
        &MemberId::from("laptop".to_owned()),
        &child,
        UnixTime::from_seconds(11),
    )
    .unwrap();
    let refused = answer(&tx, &hub(), &task().space, removal(true))
        .err()
        .unwrap();
    let message = format!("{refused:#}");
    assert!(message.contains("8 pooled"), "{message}");
    let cascaded = answer(&tx, &hub(), &task().space, removal(false))
        .err()
        .unwrap();
    let message = format!("{cascaded:#}");
    assert!(
        message.contains("8 pooled"),
        "a pooled child that came during a cascade keeps its parent: {message}"
    );
}

#[test]
fn a_read_only_scope_reads_a_pooled_space_and_changes_nothing() {
    let space = SpaceSelector::Number(7.into());
    let Vouched::Space(mut vouched) = vouched("coordinator") else {
        unreachable!("the fixture vouches for a space")
    };
    vouched.read_only = true;
    let reader = Vouched::Space(vouched);
    let status = Operation::Space(SpaceMethod::SpaceStatus {
        space: space.clone(),
    });
    assert!(matches!(
        command(&status, &space, &reader),
        Ok(Command::Status)
    ));
    let progress = Operation::Agent(AgentMethod::Progress {
        space: space.clone(),
    });
    assert!(matches!(
        command(&progress, &space, &reader),
        Ok(Command::Progress)
    ));
    let changes = [
        Operation::Space(SpaceMethod::SetSpace {
            space: space.clone(),
            change: SpaceChange::name("renamed".parse().unwrap()),
        }),
        Operation::Queue(QueueMethod::CancelPooled {
            space: space.clone(),
        }),
    ];
    for change in changes {
        let refused = command(&change, &space, &reader).err().unwrap();
        let message = format!("{refused:#}");
        assert!(message.contains("read-only"), "{message}");
    }
}

#[test]
fn a_pooled_rename_refuses_a_name_no_space_takes() {
    let space = SpaceSelector::Number(7.into());
    let caller = vouched("coordinator");
    for name in ["", "two\nlines", "\u{1b}[31mred"] {
        let rename = Operation::Space(SpaceMethod::SetSpace {
            space: space.clone(),
            change: SpaceChange::name(serde_json::from_value(json!(name)).unwrap()),
        });
        assert!(command(&rename, &space, &caller).is_err(), "{name:?}");
    }
}

#[test]
fn removing_a_waiting_start_releases_its_issues() {
    use crate::daemon::{LeftPool, LinkRecords};
    use shoal_protocol::hub::pool::CarriedLogin;

    struct Released;

    impl LinkRecords for Released {
        fn pool_issues(&self, _: &Write<'_>, _: &PooledTask) -> anyhow::Result<()> {
            Ok(())
        }

        fn grant_issues(&self, _: &Write<'_>, _: &SpaceId) -> anyhow::Result<Vec<CarriedLogin>> {
            Ok(Vec::new())
        }

        fn hand_over_issues(&self, _: &Write<'_>, _: &SpaceId) -> anyhow::Result<()> {
            panic!("a removal hands nothing over")
        }

        fn release_issues(
            &self,
            _: &Write<'_>,
            task: &PooledTask,
        ) -> anyhow::Result<Option<LeftPool>> {
            Ok(Some(LeftPool {
                space: task.space.clone(),
                name: task.name.clone(),
                logins: Vec::new(),
                issues: Vec::new(),
                origin: None,
            }))
        }
    }

    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    put(&tx, &laptop, &task(), UnixTime::from_seconds(10)).unwrap();
    let (_, left) = super::answer(&tx, (&hub(), &Released), &task().space, remove()).unwrap();
    assert_eq!(left.map(|left| left.space), Some(task().space));
}

#[test]
fn a_stopped_pooled_start_is_claimed_by_no_machine_until_resumed() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop", "server"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    put(&tx, &laptop, &task(), UnixTime::from_seconds(10)).unwrap();
    let space = SpaceSelector::Number(7.into());
    let caller = vouched("coordinator");
    let stop = Operation::Removal(RemovalMethod::StopSpace {
        space: space.clone(),
        acknowledge_unproven: false,
        launches: shoal_protocol::protocol::QueuedLaunches::Cancel,
        processes: shoal_protocol::protocol::UntrackedProcesses::Keep,
    });
    let stop = command(&stop, &space, &caller).unwrap();

    let stopped = answer(&tx, &hub(), &task().space, stop).unwrap();
    assert!(matches!(stopped, Body::StoppedSpace(stopped) if stopped.saved));
    let Body::ReportedStatus(status) = answer(&tx, &hub(), &task().space, Command::Status).unwrap()
    else {
        panic!("a status answers with the pooled space");
    };
    assert_eq!(status.space.space.resumable, Some(Resumable::Saved));
    let server = MemberId::from("server".to_owned());
    let claimed = claim(&tx, &task().space, &server, UnixTime::from_seconds(20)).unwrap();
    assert!(claimed.is_none(), "no machine claims a stopped start");

    let resume = Operation::Agent(AgentMethod::ResumeAgent {
        space: space.clone(),
        resume: Default::default(),
    });
    let resume = command(&resume, &space, &caller).unwrap();
    let resumed = answer(&tx, &hub(), &task().space, resume).unwrap();
    assert!(matches!(resumed, Body::Resume(ResumeOutcome::Pooled)));
    let claimed = claim(&tx, &task().space, &server, UnixTime::from_seconds(30)).unwrap();
    assert!(claimed.is_some(), "a resumed start goes to a machine");
}

#[test]
fn a_resume_of_a_waiting_pooled_start_has_nothing_to_resume() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    put(&tx, &laptop, &task(), UnixTime::from_seconds(10)).unwrap();

    let resumed = answer(&tx, &hub(), &task().space, Command::Resume).unwrap();
    assert!(matches!(
        resumed,
        Body::Resume(ResumeOutcome::Nothing { .. })
    ));
}

#[test]
fn a_pooled_resume_refuses_what_only_a_started_agent_takes() {
    let space = SpaceSelector::Number(7.into());
    let resume = |resume| {
        let resume = Operation::Agent(AgentMethod::ResumeAgent {
            space: space.clone(),
            resume,
        });
        command(&resume, &space, &Vouched::User)
    };
    let now = shoal_protocol::model::AgentResume {
        now: true,
        ..Default::default()
    };
    let message = format!("{:#}", resume(now).err().unwrap());
    assert!(message.contains("shoal queue start"), "{message}");
    assert!(matches!(resume(Default::default()), Ok(Command::Resume)));
}

#[test]
fn a_read_only_coordinator_cannot_change_pooled_blockers() {
    let space = SpaceSelector::Number(7.into());
    let set = Operation::Space(SpaceMethod::SetSpace {
        space: space.clone(),
        change: SpaceChange {
            add_blocker: vec!["i5".into()],
            ..Default::default()
        },
    });
    let mut caller = vouched("coordinator");
    assert!(matches!(
        command(&set, &space, &caller),
        Ok(Command::Set(_))
    ));
    let Vouched::Space(scope) = &mut caller else {
        unreachable!()
    };
    scope.read_only = true;
    let refusal = command(&set, &space, &caller).err().unwrap();
    assert!(refusal.to_string().contains("read-only"), "{refusal}");
}
