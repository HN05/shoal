use std::sync::Mutex;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::PooledTask,
    model::{Actor, IssueAssignee},
    test_support::pooled_task,
};
use shoal_store::Write;

use super::{carry, confirmed};
use crate::{
    daemon::{LeftPool, LinkRecords},
    pool::records::{self, entries, put},
    time::UnixTime,
};

/// The links' records of one pooled start, which carry `carried` and
/// record what the pool asked of them.
#[derive(Default)]
struct Recorded {
    carried: Vec<IssueAssignee>,
    calls: Mutex<Vec<&'static str>>,
}

impl Recorded {
    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, name: &'static str) {
        self.calls.lock().unwrap().push(name);
    }
}

impl LinkRecords for Recorded {
    fn pool_issues(&self, _: &Write<'_>, _: &PooledTask) -> Result<()> {
        self.call("pool");
        Ok(())
    }

    fn grant_issues(&self, _: &Write<'_>, _: &SpaceId) -> Result<Vec<IssueAssignee>> {
        self.call("grant");
        Ok(self.carried.clone())
    }

    fn hand_over_issues(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        self.call("hand over");
        Ok(())
    }

    fn release_issues(&self, _: &Write<'_>, task: &PooledTask) -> Result<Option<LeftPool>> {
        self.call("release");
        Ok(Some(LeftPool {
            space: task.space.clone(),
            name: task.name.clone(),
            logins: Vec::new(),
            issues: task.issues.clone(),
            origin: None,
        }))
    }
}

fn database() -> Connection {
    crate::test_support::with_machines(&["laptop", "server"])
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn task() -> PooledTask {
    pooled_task("pooled", 7, "laptop", (None, 10))
}

fn login() -> IssueAssignee {
    IssueAssignee {
        url: "https://forge.example/team/repo/issues/7".parse().unwrap(),
        account: Actor::User,
        added: true,
    }
}

#[test]
fn a_grant_keeps_the_logins_it_carries_in_its_record() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let links = Recorded {
        carried: vec![login()],
        ..Recorded::default()
    };
    put(&tx, &member("laptop"), &task(), UnixTime::from_seconds(20)).unwrap();
    let granted = records::claim(
        &tx,
        &task().space,
        &member("server"),
        UnixTime::from_seconds(30),
    );
    let granted = carry(&tx, &links, granted.unwrap().unwrap()).unwrap();
    assert_eq!(granted.assignees, [login()]);
    // A claimer that reads its grants again finds them too.
    let kept = entries(&tx.state());
    assert_eq!(kept[0].task.assignees, [login()]);
}

#[test]
fn a_recorded_space_takes_the_assignees_over() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let links = Recorded::default();
    let left = confirmed(&tx, &links, &task(), true).unwrap();
    assert!(left.is_none());
    assert_eq!(links.calls(), ["hand over"]);
}

#[test]
fn a_refused_start_takes_its_assignees_back() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let links = Recorded::default();
    let left = confirmed(&tx, &links, &task(), false).unwrap();
    assert_eq!(left.map(|left| left.space), Some(task().space));
    assert_eq!(links.calls(), ["release"]);
}
