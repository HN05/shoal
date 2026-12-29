use std::{fs, sync::atomic::Ordering, thread};

use super::*;
use crate::{
    ledger::MAX_RECORDS,
    stand_in::{Fault, Files, Request, Site, make, remove, run},
};

const ANN: u32 = 1000;
const BEN: u32 = 1001;

fn done(answer: Result<Answer, Refusal>) {
    assert_eq!(answer, Ok(Answer::Done));
}

fn rejected(answer: Result<Answer, Refusal>) {
    assert!(matches!(answer, Err(Refusal::Rejected(_))), "{answer:?}");
}

fn unsettled(answer: Result<Answer, Refusal>) {
    assert!(matches!(answer, Err(Refusal::Unsettled(_))), "{answer:?}");
}

#[test]
fn a_run_takes_effect_once_however_often_it_is_asked_for() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();

    done(runs.perform(ANN, make("a")));
    done(runs.perform(ANN, make("a")));
    done(site.runs().perform(ANN, make("a")));

    assert_eq!(site.made(ANN), ["a"]);
    assert_eq!(runs.operations.attempts.load(Ordering::SeqCst), 1);
}

#[test]
fn a_removed_target_can_be_asked_for_again() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();
    done(runs.perform(ANN, make("a")));

    done(runs.perform(ANN, remove("b", "a")));
    done(runs.perform(ANN, remove("b", "a")));

    assert!(site.made(ANN).is_empty());
    rejected(runs.perform(ANN, remove("c", "a")));
}

#[test]
fn an_id_reused_for_something_else_is_rejected() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();
    done(runs.perform(ANN, make("a")));

    rejected(runs.perform(ANN, remove("a", "a")));

    assert_eq!(site.made(ANN), ["a"]);
}

#[test]
fn a_user_reaches_only_their_own_records() {
    let site = Site::serving(&[ANN, BEN]);
    let runs = site.runs();
    done(runs.perform(ANN, make("a")));

    rejected(runs.perform(BEN, remove("b", "a")));
    rejected(runs.perform(ANN, remove("b", "never-made")));

    assert_eq!(site.made(ANN), ["a"]);
}

#[test]
fn a_target_that_became_another_thing_stays() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();
    done(runs.perform(ANN, make("a")));
    let file = site.files(ANN).join("a");
    // Both exist at once, so they cannot share an inode.
    fs::write(site.files(ANN).join("swapped"), "mine").unwrap();
    fs::rename(site.files(ANN).join("swapped"), &file).unwrap();

    rejected(runs.perform(ANN, remove("b", "a")));

    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
}

#[test]
fn a_user_the_policy_does_not_name_is_denied() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();

    assert_eq!(runs.authorize(BEN), Err(Refusal::Denied));
    assert_eq!(runs.status(BEN), Err(Refusal::Denied));
    assert_eq!(runs.perform(BEN, make("a")), Err(Refusal::Denied));
    assert_eq!(runs.perform(0, make("a")), Err(Refusal::Denied));
}

#[test]
fn a_changed_policy_holds_from_the_next_request() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();
    done(runs.perform(ANN, make("a")));

    site.write_policy(&[]);
    assert_eq!(runs.perform(ANN, remove("b", "a")), Err(Refusal::Denied));

    site.write_policy_text("broken");
    assert_eq!(runs.status(ANN), Err(Refusal::Misconfigured));

    fs::remove_file(site.policy()).unwrap();
    assert_eq!(runs.status(ANN), Err(Refusal::Misconfigured));
    assert_eq!(site.made(ANN), ["a"]);
}

#[test]
fn an_interrupted_run_settles_at_its_next_attempt() {
    for fault in [Fault::BeforeEffect, Fault::AfterEffect] {
        let site = Site::serving(&[ANN]);
        let runs = site.runs_with(Files::failing(fault));
        unsettled(runs.perform(ANN, make("a")));

        done(runs.perform(ANN, make("a")));

        assert_eq!(site.made(ANN), ["a"], "{fault:?}");
        done(runs.perform(ANN, remove("b", "a")));
        assert!(site.made(ANN).is_empty(), "{fault:?}");
    }
}

#[test]
fn a_restarted_service_settles_what_the_last_one_left() {
    for fault in [Fault::BeforeEffect, Fault::AfterEffect] {
        let site = Site::serving(&[ANN, BEN]);
        done(site.runs().perform(ANN, make("a")));
        unsettled((site.runs_with(Files::failing(fault))).perform(ANN, remove("b", "a")));
        unsettled((site.runs_with(Files::failing(fault))).perform(BEN, make("c")));

        let restarted = site.runs();
        restarted.recover(ANN).unwrap();
        restarted.recover(BEN).unwrap();

        assert!(site.made(ANN).is_empty(), "{fault:?}");
        assert_eq!(site.made(BEN), ["c"], "{fault:?}");
        let settled = restarted.operations.attempts.load(Ordering::SeqCst);
        done(restarted.perform(ANN, remove("b", "a")));
        done(restarted.perform(BEN, make("c")));
        let attempts = restarted.operations.attempts.load(Ordering::SeqCst);
        assert_eq!(attempts, settled, "the answers came from the ledger");
    }
}

#[test]
fn a_revoked_users_interrupted_run_waits_for_the_policy() {
    let site = Site::serving(&[ANN]);
    unsettled((site.runs_with(Files::failing(Fault::BeforeEffect))).perform(ANN, make("a")));
    site.write_policy(&[]);
    assert_eq!(site.runs().recover(ANN), Err(Refusal::Denied));
    assert!(site.made(ANN).is_empty());

    site.write_policy(&[ANN]);
    site.runs().recover(ANN).unwrap();
    assert_eq!(site.made(ANN), ["a"]);
}

#[test]
fn a_revoked_user_without_an_interrupted_run_has_nothing_to_recover() {
    let site = Site::serving(&[ANN]);
    done(site.runs().perform(ANN, make("a")));
    site.write_policy(&[]);

    assert_eq!(site.runs().recover(ANN), Ok(()));
}

/// The attempt may have crashed the service, as far as the next one knows.
#[test]
fn a_run_whose_recovery_fails_waits_for_its_caller() {
    let site = Site::serving(&[ANN]);
    let failing = || site.runs_with(Files::failing(Fault::BeforeEffect));
    unsettled(failing().perform(ANN, make("a")));
    failing().recover(ANN).unwrap();

    let restarted = site.runs();
    restarted.recover(ANN).unwrap();
    assert_eq!(restarted.operations.attempts.load(Ordering::SeqCst), 0);

    done(restarted.perform(ANN, make("a")));
    assert_eq!(site.made(ANN), ["a"]);
}

#[test]
fn an_unreadable_ledger_stops_only_its_users_runs() {
    let site = Site::serving(&[ANN, BEN]);
    site.write_ledger(ANN, "{}");
    let runs = site.runs();

    unsettled(runs.recover(ANN).map(|()| Answer::Done));
    unsettled(runs.perform(ANN, make("a")));
    done(runs.perform(BEN, make("a")));

    assert!(site.made(ANN).is_empty());
    let kept = fs::read_to_string(site.state().join(file_name(ANN))).unwrap();
    assert_eq!(kept, "{}");
}

#[test]
fn a_run_the_ledger_cannot_record_takes_no_effect() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();
    // A directory in the place of the staged file fails the write.
    fs::create_dir(site.state().join(file_name(ANN) + ".new")).unwrap();

    unsettled(runs.perform(ANN, make("a")));

    assert!(site.made(ANN).is_empty());
}

#[test]
fn a_full_ledger_still_retires_records() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();
    done(runs.perform(ANN, make("a")));
    let ledger = site.state().join(file_name(ANN));
    let mut stored: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(ledger).unwrap()).unwrap();
    let records = stored["records"].as_object_mut().unwrap();
    let record = records["a"].clone();
    records.extend((1..MAX_RECORDS).map(|other| (format!("r-{other}"), record.clone())));
    site.write_ledger(ANN, &stored.to_string());

    rejected(runs.perform(ANN, make("b")));
    assert_eq!(site.made(ANN), ["a"]);

    done(runs.perform(ANN, remove("c", "a")));
    done(runs.perform(ANN, make("b")));
    assert_eq!(site.made(ANN), ["b"]);
}

#[test]
fn only_a_guarding_record_needs_the_service() {
    let site = Site::serving(&[ANN]);
    let runs = site.runs();
    done(runs.perform(ANN, make("a")));
    assert!(!runs.obliged());

    let operation = Request::Make { guarded: true };
    let guard = Perform {
        id: run("guard"),
        operation,
    };
    done(runs.perform(ANN, guard));
    assert!(runs.obliged());
    assert!(site.runs().obliged(), "the ledger keeps the obligation");

    done(runs.perform(ANN, remove("b", "guard")));
    assert!(!runs.obliged());
}

#[test]
fn an_unreadable_ledger_may_hold_an_obligation() {
    let site = Site::serving(&[ANN]);
    site.write_ledger(ANN, "{}");
    assert!(site.runs().obliged());
}

#[test]
fn callers_at_once_get_one_effect_per_run() {
    let site = Site::serving(&[ANN, BEN]);
    let runs = site.runs();

    thread::scope(|scope| {
        for uid in [ANN, BEN] {
            for id in ["a", "a", "a", "b", "b"] {
                let runs = &runs;
                scope.spawn(move || done(runs.perform(uid, make(id))));
            }
        }
    });

    assert_eq!(site.made(ANN), ["a", "b"]);
    assert_eq!(site.made(BEN), ["a", "b"]);
    assert_eq!(runs.operations.attempts.load(Ordering::SeqCst), 4);
}
