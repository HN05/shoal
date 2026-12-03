use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{
        pool::{Claim, PoolEntry, PooledTask, PooledWork},
        routing::Vouched,
    },
    launches::Launch,
};
use shoal_schedule::placement::snapshot::{Lifetime, Request};

use super::here;
use crate::time::UnixTime;

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

/// The task of `space`, which `holder` holds, claimed by `claimer` if any.
fn entry(space: &str, holder: &str, claimer: Option<&str>) -> PoolEntry {
    PoolEntry {
        task: PooledTask {
            space: space.to_owned().into(),
            number: 3.into(),
            name: "child".parse().unwrap(),
            request: Request {
                origin: None,
                base: None,
                agent: None,
                lifetime: Lifetime::Lasting,
                caller: member(holder),
                parent: None,
                skipped: Vec::new(),
                origin_elsewhere: false,
            },
            pinned: None,
            priority: None,
            queued_at: UnixTime::from_seconds(0),
            work: PooledWork::Start {
                launch: Box::new(Launch::default()),
                caller: Vouched::User,
            },
        },
        holder: member(holder),
        pooled_at: UnixTime::from_seconds(0),
        claim: claimer.map(|machine| Claim {
            machine: member(machine),
            at: UnixTime::from_seconds(1),
        }),
        withdrawn: false,
        ended: false,
    }
}

#[test]
fn a_machine_has_the_tasks_it_claimed_and_those_it_holds_unclaimed() {
    let entries = vec![
        entry("held", "laptop", None),
        entry("claimed", "server", Some("laptop")),
        entry("taken", "laptop", Some("server")),
    ];
    let mut spaces: Vec<String> = (here(entries, &member("laptop")).into_iter())
        .map(|space| space.to_string())
        .collect();
    spaces.sort();
    assert_eq!(spaces, ["claimed", "held"]);
}
