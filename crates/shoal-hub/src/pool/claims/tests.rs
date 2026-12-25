use shoal_protocol::test_support::pooled_task;

use shoal_ids::space_ids::SpaceId;

use super::{
    Claimed, Step, Work, all, bid, bidding, claim, forget, forget_without_hub, grant, recording,
    set, start_unsettled, step_of, win_handover,
};

pub(super) fn claims() -> Vec<Claimed> {
    let claimed = |at: usize, step, repository: Option<&str>| Claimed {
        space: SpaceId::from(format!("space-{at}")),
        step,
        work: match step {
            Step::Queued => Work::Job { memory: None },
            _ => Work::Start,
        },
        repository: repository.map(|id| id.to_owned().into()),
        blocker_revision: 0,
        displaces: false,
        asked_at_once: false,
    };
    let job_bid = Claimed {
        work: Work::Job {
            memory: Some(1 << 30),
        },
        displaces: true,
        ..claimed(4, Step::Bidding, Some("repo"))
    };
    vec![
        claimed(0, Step::Bidding, Some("repo")),
        claimed(1, Step::Claimed, None),
        claimed(2, Step::Recorded, None),
        claimed(3, Step::Queued, None),
        job_bid,
        Claimed {
            work: Work::LightStart,
            ..claimed(5, Step::Claimed, Some("repo"))
        },
        Claimed {
            work: Work::Handover,
            ..claimed(6, Step::Claimed, Some("repo"))
        },
        Claimed {
            asked_at_once: true,
            ..claimed(7, Step::Claimed, Some("repo"))
        },
    ]
}

#[test]
fn a_claim_keeps_its_step_until_it_is_forgotten() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    claim(&tx, &space, Work::Start);
    assert_eq!(step_of(&tx.state(), &space), Some(Step::Claimed));
    set(&tx, &space, Step::Recorded);
    let claims = all(&tx.state());
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].step, Step::Recorded);
    forget(&tx, &space);
    assert!(all(&tx.state()).is_empty());
    assert_eq!(step_of(&tx.state(), &space), None);
}

#[test]
fn only_a_claim_at_its_first_step_may_be_recorded_again() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let [cut_off, recorded] = ["cut-off", "recorded"].map(|space| {
        let space = pooled_task(space, 7, "laptop", (None, 10)).space;
        claim(&tx, &space, Work::Start);
        space
    });
    set(&tx, &recorded, Step::Recorded);
    // A light start's claim is recorded again as a start's is.
    let light = pooled_task("light", 9, "laptop", (None, 10)).space;
    claim(&tx, &light, Work::LightStart);
    // A hand-over's claim records nothing: the hub continues its space.
    let handed = pooled_task("handed", 8, "laptop", (None, 10)).space;
    claim(&tx, &handed, Work::Handover);
    let recorded_again = [cut_off.clone(), light.clone()].into();
    assert_eq!(recording(&tx.state()), recorded_again);
    assert!(start_unsettled(&tx.state(), &cut_off));
    assert!(start_unsettled(&tx.state(), &light));
    assert!(!start_unsettled(&tx.state(), &handed));
}

#[test]
fn a_bid_holds_its_claim_until_the_hub_grants_it() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    bid(&tx, (&space, None), 3, Work::Start, true);
    let bids = bidding(&tx.state());
    let bids: Vec<_> = (bids.iter())
        .map(|claimed| (&claimed.space, claimed.blocker_revision, claimed.displaces))
        .collect();
    assert_eq!(bids, [(&space, 3, true)]);
    claim(&tx, &space, Work::Start);
    bid(&tx, (&space, None), 0, Work::Start, false);
    assert_eq!(step_of(&tx.state(), &space), Some(Step::Claimed));
    assert!(bidding(&tx.state()).is_empty());
}

#[test]
fn a_machine_in_no_hub_forgets_its_bids_and_job_claims() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let job = Work::Job { memory: None };
    let [bidding_for, claimed, job_claimed] = [
        ("bidding", Work::Start),
        ("claimed", Work::Start),
        ("job", job),
    ]
    .map(|(space, work)| {
        let space = pooled_task(space, 7, "laptop", (None, 10)).space;
        bid(&tx, (&space, None), 0, work, false);
        space
    });
    set(&tx, &claimed, Step::Claimed);
    set(&tx, &job_claimed, Step::Claimed);
    assert!(forget_without_hub(&tx));
    assert_eq!(step_of(&tx.state(), &bidding_for), None);
    assert_eq!(step_of(&tx.state(), &job_claimed), None);
    assert_eq!(step_of(&tx.state(), &claimed), Some(Step::Claimed));
    assert!(!forget_without_hub(&tx), "no claim is left to forget");
}

#[test]
fn a_job_claim_keeps_what_it_holds_room_for_through_its_steps() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let space = pooled_task("pooled", 7, "laptop", (None, 10)).space;
    let work = Work::Job {
        memory: Some(1 << 30),
    };
    bid(&tx, (&space, None), 0, work, false);
    set(&tx, &space, Step::Recorded);
    assert_eq!(
        (all(&tx.state()).iter())
            .map(|claimed| claimed.work)
            .collect::<Vec<_>>(),
        [work]
    );
}

#[test]
fn a_light_start_s_bid_stays_light_through_its_grant() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let task = pooled_task("light", 7, "laptop", (None, 10));
    bid(&tx, (&task.space, None), 0, Work::LightStart, false);
    assert_eq!(grant(&tx, &task), Step::Claimed);
    let works: Vec<Work> = (all(&tx.state()).iter())
        .map(|claimed| claimed.work)
        .collect();
    assert_eq!(works, [Work::LightStart]);
}

#[test]
fn a_grant_moves_a_bid_on_and_holds_room_for_the_granted_work() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let start = pooled_task("start", 7, "laptop", (None, 10));
    assert_eq!(grant(&tx, &start), Step::Claimed, "a claim it lacked");
    let mut job = pooled_task("job", 8, "laptop", (None, 10));
    job.work = shoal_protocol::hub::pool::PooledWork::CiJob {
        job: Box::new(
            serde_json::from_value(serde_json::json!({
                "job": {"handle": "h1", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
                "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": "other"},
            }))
            .unwrap(),
        ),
    };
    let bid_for = Work::Job {
        memory: Some(1 << 30),
    };
    bid(&tx, (&job.space, None), 0, bid_for, false);
    assert_eq!(grant(&tx, &job), Step::Claimed, "the bid it won");
    let cut_off = pooled_task("cut-off", 9, "laptop", (None, 10)).space;
    claim(&tx, &cut_off, Work::Start);
    let cut_off_job = shoal_protocol::hub::pool::PooledTask {
        space: cut_off.clone(),
        ..job.clone()
    };
    assert_eq!(grant(&tx, &cut_off_job), Step::Claimed);
    let mut works: Vec<_> = (all(&tx.state()).into_iter())
        .map(|claimed| (claimed.space.to_string(), claimed.work))
        .collect();
    works.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        works,
        [
            ("cut-off".to_owned(), Work::Job { memory: None }),
            ("job".to_owned(), bid_for),
            ("start".to_owned(), Work::Start),
        ]
    );
}

#[test]
fn a_grant_the_user_asked_for_marks_the_claim_of_a_bid_or_a_new_one() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let mut asked = pooled_task("asked", 7, "laptop", (None, 10));
    let shoal_protocol::hub::pool::PooledWork::Start { asked_at_once, .. } = &mut asked.work else {
        unreachable!()
    };
    *asked_at_once = true;
    let mut unbid = asked.clone();
    unbid.space = SpaceId::from("unbid".to_owned());
    let won = pooled_task("won", 8, "laptop", (None, 10));
    bid(&tx, (&asked.space, None), 0, Work::Start, false);
    bid(&tx, (&won.space, None), 0, Work::Start, false);
    for task in [&asked, &unbid, &won] {
        assert_eq!(grant(&tx, task), Step::Claimed);
    }
    let asked: std::collections::BTreeSet<_> = (all(&tx.state()).into_iter())
        .filter(|claimed| claimed.asked_at_once)
        .map(|claimed| claimed.space.to_string())
        .collect();
    assert_eq!(asked, ["asked".to_owned(), "unbid".to_owned()].into());
}

/// A machine the hub asks to continue a space it bid for records its claim
/// won before it imports, whatever its bid's answer said so far; a machine
/// that never bid records none.
#[test]
fn a_hand_over_s_import_records_its_bid_won() {
    let mut db = crate::test_support::with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let space = pooled_task("handed", 7, "laptop", (None, 10)).space;
    bid(&tx, (&space, None), 0, Work::Start, false);
    win_handover(&tx, &space);
    let claimed: Vec<_> = (all(&tx.state()).iter())
        .map(|claimed| (claimed.step, claimed.work))
        .collect();
    assert_eq!(claimed, [(Step::Claimed, Work::Handover)]);
    let unbid = pooled_task("unbid", 8, "laptop", (None, 10)).space;
    win_handover(&tx, &unbid);
    assert_eq!(step_of(&tx.state(), &unbid), None);
}
