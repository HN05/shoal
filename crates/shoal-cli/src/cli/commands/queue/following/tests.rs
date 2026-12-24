use std::sync::Mutex;

use super::*;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::protocol::{ErrorCode, RemoteError};

fn on_machine(id: &str, kind: &str, machine: &str) -> QueueTarget {
    QueueTarget::Entry(Box::new(
        serde_json::from_value(serde_json::json!({
            "machine": {"id": machine, "name": machine},
            "here": false,
            "entry": {
                "id": id,
                "kind": kind,
                "repository_id": "repo",
                "name": "rust",
                "agent": "",
                "issue_title": null,
                "state": "queued",
                "position": 1,
                "created_at": 0,
                "space_id": "job-space",
            },
        }))
        .unwrap(),
    ))
}

fn pooled() -> QueueTarget {
    let entry = serde_json::json!({"id": "job-space", "number": 774, "name": "rust"});
    QueueTarget::Pooled(serde_json::from_value(entry).unwrap())
}

fn s774() -> SpaceSelector {
    SpaceSelector::Number(SpaceNumber::new(774))
}

fn gone() -> anyhow::Error {
    let message = "machine desktop: a759f1f0 is not in the agent queue".into();
    let code = ErrorCode::NotFound;
    RemoteError { code, message }.into()
}

/// A hub network in which the work moves to the next of `places` each time
/// a start of it fails, and a start succeeds only at the last.
struct Moving {
    places: Mutex<Vec<QueueTarget>>,
    tried: Mutex<Vec<QueueTarget>>,
    /// What the first start that fails is refused with, else that the
    /// entry is not found.
    refusal: Mutex<Option<anyhow::Error>>,
    /// The start names the machine that starts pooled work.
    machine: Mutex<bool>,
}

impl Moving {
    fn new(places: Vec<QueueTarget>) -> Self {
        Self {
            places: Mutex::new(places),
            tried: Mutex::default(),
            refusal: Mutex::default(),
            machine: Mutex::default(),
        }
    }
}

impl Starts for Moving {
    type Started = ();

    async fn start(&self, target: &QueueTarget) -> Result<()> {
        self.tried.lock().unwrap().push(target.clone());
        let mut places = self.places.lock().unwrap();
        if places.len() > 1 {
            places.remove(0);
            return Err(self.refusal.lock().unwrap().take().unwrap_or_else(gone));
        }
        Ok(())
    }

    async fn work(&self, _target: &QueueTarget) -> Option<SpaceSelector> {
        Some(s774())
    }

    async fn resolve(&self, _work: &SpaceSelector) -> Result<QueueTarget> {
        Ok(self.places.lock().unwrap()[0].clone())
    }

    fn unfit(&self, target: &QueueTarget) -> Option<&'static str> {
        let machine = *self.machine.lock().unwrap();
        (machine && matches!(target, QueueTarget::Entry(_))).then_some("--machine")
    }
}

#[tokio::test]
async fn a_start_follows_a_job_its_machine_gave_back_to_the_pool() {
    let desktop = on_machine("a759f1f0", "job", "desktop");
    let moving = Moving::new(vec![desktop.clone(), pooled()]);

    start(&moving, desktop.clone()).await.unwrap();

    assert_eq!(*moving.tried.lock().unwrap(), [desktop, pooled()]);
}

#[tokio::test]
async fn a_start_follows_a_pooled_start_a_machine_claimed() {
    let laptop = on_machine("b1", "launch", "laptop");
    let moving = Moving::new(vec![pooled(), laptop.clone()]);

    start(&moving, pooled()).await.unwrap();

    assert_eq!(*moving.tried.lock().unwrap(), [pooled(), laptop]);
}

#[tokio::test]
async fn a_start_gives_up_on_work_that_keeps_moving() {
    let places = (0..=MOVES + 1).map(|place| match place % 2 {
        0 => on_machine(&format!("e{place}"), "job", "desktop"),
        _ => pooled(),
    });
    let moving = Moving::new(places.collect());
    let first = moving.places.lock().unwrap()[0].clone();

    let refused = start(&moving, first).await.unwrap_err().to_string();

    assert_eq!(moving.tried.lock().unwrap().len(), MOVES + 1);
    assert_eq!(
        refused,
        "s774 kept moving as it started and now waits in machine desktop's queue; shoal queue start s774 starts it there"
    );
}

#[tokio::test]
async fn a_start_never_follows_a_command() {
    let tests = on_machine("tests", "command", "desktop");
    let moving = Moving::new(vec![tests.clone(), pooled()]);

    let refused = start(&moving, tests).await.unwrap_err();

    assert_eq!(refused.to_string(), gone().to_string());
    assert_eq!(moving.tried.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_start_for_a_machine_refuses_work_a_machine_claimed() {
    let laptop = on_machine("b1", "launch", "laptop");
    let moving = Moving::new(vec![pooled(), laptop]);
    *moving.machine.lock().unwrap() = true;

    let refused = start(&moving, pooled()).await.unwrap_err();

    assert_eq!(
        refused.to_string(),
        "s774 moved to machine laptop's queue as it started, where --machine does not apply; shoal queue start s774 without --machine starts it there"
    );
    assert_eq!(moving.tried.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_start_that_fails_otherwise_is_not_followed() {
    let desktop = on_machine("a759f1f0", "job", "desktop");
    let moving = Moving::new(vec![desktop.clone(), pooled()]);
    let unanswered = "machine desktop: the request's result is unknown";
    *moving.refusal.lock().unwrap() = Some(anyhow!(unanswered));

    let refused = start(&moving, desktop).await.unwrap_err();

    assert_eq!(refused.to_string(), unanswered);
    assert_eq!(moving.tried.lock().unwrap().len(), 1);
}

#[test]
fn a_refusal_where_the_work_still_waits_stands() {
    let desktop = on_machine("a759f1f0", "job", "desktop");
    let blocked = anyhow!("rust is blocked by s12");

    let next = after_failure(&s774(), &desktop, blocked, Ok(desktop.clone()), true);

    assert!(matches!(next, Next::Refuse(error) if error.to_string() == "rust is blocked by s12"));
}

#[test]
fn a_job_its_machine_queued_again_is_followed_to_its_new_entry() {
    let desktop = on_machine("a759f1f0", "job", "desktop");
    let again = on_machine("c3", "job", "desktop");

    let next = after_failure(&s774(), &desktop, gone(), Ok(again.clone()), true);

    assert!(matches!(next, Next::Start(target) if target == again));
}

#[test]
fn work_that_left_every_queue_is_named_with_where_it_last_waited() {
    let desktop = on_machine("a759f1f0", "job", "desktop");
    let message = "s774 is not in the agent queue".into();
    let left = Err(RemoteError {
        code: ErrorCode::NotFound,
        message,
    }
    .into());

    let Next::Refuse(refused) = after_failure(&s774(), &desktop, gone(), left, true) else {
        panic!("work that waits nowhere is started");
    };

    assert_eq!(
        refused.to_string(),
        "s774 no longer waits in any queue: it last waited in machine desktop's queue, which started it or gave it up; shoal status s774 shows where it is"
    );
}

#[test]
fn a_failure_to_find_the_work_again_says_so() {
    let desktop = on_machine("a759f1f0", "job", "desktop");
    let unreachable = Err(anyhow!("the hub is unreachable"));

    let Next::Refuse(refused) = after_failure(&s774(), &desktop, gone(), unreachable, true) else {
        panic!("work nobody found is started");
    };

    assert_eq!(
        format!("{refused:#}"),
        "s774 left machine desktop's queue, and finding where it waits now failed: the hub is unreachable"
    );
}
