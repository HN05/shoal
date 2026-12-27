use super::*;
use crate::queue::waits::{Hold, WaitKind, WaitRank, WaitReason};
use shoal_daemon_base::run_usage::RunKey;
use shoal_protocol::{priority::Priority, rank::Tier, runs::CommandKey};

const REASONS: [WaitReason; 21] = [
    WaitReason::Memory,
    WaitReason::Disk,
    WaitReason::MaxHeavyAgents,
    WaitReason::MaxJobs,
    WaitReason::RepositoryLimit,
    WaitReason::Permits,
    WaitReason::Reading,
    WaitReason::Cpu,
    WaitReason::Moving,
    WaitReason::Hub,
    WaitReason::UpstreamLimit,
    WaitReason::Blocked,
    WaitReason::Update,
    WaitReason::Recovery,
    WaitReason::Other,
    WaitReason::Unestimated,
    WaitReason::Booking,
    WaitReason::Build,
    WaitReason::Pressure,
    WaitReason::SeedBuild,
    WaitReason::Cache,
];

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// A wait of `kind` for `run`, holding each sample a different part.
fn wait(number: usize, kind: WaitKind, run: Option<RunKey>) -> QueueWait {
    QueueWait {
        entry: format!("entry-{number}").into(),
        kind,
        repository: Some("repo".into()),
        space: Some("work".into()),
        run,
        rank: Some(WaitRank {
            priority: Priority::NORMAL,
            tier: Tier::Finishing,
            base: Tier::New,
        }),
        light: false,
        memory: Some(1 << 30),
        queued_at: at(10),
        holds: vec![Hold {
            reason: WaitReason::Memory,
            seconds: 60,
        }],
        pooled: false,
    }
}

/// A wait of each kind, each reason and each run key, with each optional
/// part present and absent.
fn waits() -> Vec<QueueWait> {
    let command = RunKey::Command(CommandKey::Named("test".into()));
    let job = RunKey::CiJob {
        workflow: "ci.yml".into(),
        name: "rust".into(),
        labels: vec!["linux".into(), "shoal".into()].into(),
    };
    let mut waits = vec![
        wait(0, WaitKind::Launch, None),
        wait(1, WaitKind::Restore, None),
        // As an upgrade leaves a wait whose CI run it discarded.
        wait(2, WaitKind::Job, None),
        wait(3, WaitKind::Review, None),
        wait(4, WaitKind::Command, Some(command)),
        wait(5, WaitKind::SeedBuild, None),
    ];
    waits[2].pooled = true;
    waits[2].rank = Some(WaitRank {
        priority: Priority::URGENT,
        tier: Tier::Checking,
        base: Tier::Checking,
    });
    waits[1].rank = Some(WaitRank {
        priority: Priority::LOW,
        tier: Tier::Started,
        base: Tier::Conflicting,
    });
    let argv = RunKey::Command(CommandKey::Argv(vec!["cargo".into(), "test".into()]));
    waits.push(wait(7, WaitKind::Command, Some(argv)));
    let mut chat = wait(6, WaitKind::Launch, None);
    (chat.repository, chat.space, chat.rank, chat.memory) = (None, None, None, None);
    chat.light = true;
    chat.holds = (REASONS.iter().enumerate())
        .map(|(seconds, reason)| Hold {
            reason: *reason,
            seconds: seconds as u64 + 1,
        })
        .collect();
    waits.push(chat);
    let warming = RunKey::SeedBuild {
        cache: "target".into(),
    };
    waits.push(wait(8, WaitKind::SeedBuild, Some(warming)));
    let mut candidate = wait(9, WaitKind::Job, None);
    candidate.rank = Some(WaitRank {
        priority: Priority::NORMAL,
        tier: Tier::Merging,
        base: Tier::Merging,
    });
    waits.push(candidate);
    waits.push(wait(10, WaitKind::Job, Some(job)));
    waits
}

/// The waits as their records keep them, started a second apart in the
/// order recorded, as their migration sample's rows hold them.
pub(crate) fn samples() -> Vec<StoredWait> {
    (waits().into_iter().zip(1..))
        .map(|(wait, number)| StoredWait {
            number,
            started_at: at(99 + number),
            wait,
        })
        .collect()
}

#[test]
fn waits_read_back_from_when_they_started_and_go_after_the_runs_window() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [first, second, third] = [0, 1, 2].map(|n| wait(n, WaitKind::Launch, None));
    let week = DEMAND_WINDOW.as_secs() as i64;
    record_waits(&tx, at(100), [first]);
    record_waits(&tx, at(200), [second.clone()]);

    record_waits(&tx, at(150 + week), [third.clone()]);

    let read = waits_since(&tx.state(), at(0));
    let kept: Vec<_> = read.iter().map(|started| started.at).collect();
    assert_eq!(kept, [at(200), at(150 + week)]);
    assert_eq!(read[0].wait, second);
    let since = waits_since(&tx.state(), at(201));
    assert_eq!(
        since
            .into_iter()
            .map(|started| started.wait)
            .collect::<Vec<_>>(),
        [third]
    );
}
