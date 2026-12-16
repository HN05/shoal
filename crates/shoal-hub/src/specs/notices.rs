use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        notices::{Notice, NoticeId, ThreadChange},
    },
    threads::CloseCause,
};
use std::collections::VecDeque;

use crate::{
    notices::{
        admission::{Decision, Snapshot, decide},
        cursor::{Channel, accept},
    },
    queue::delivery::{Disposition, disposition},
};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct State {
    issued: u64,
    accepted: u64,
    applied: u64,
    outbox: VecDeque<u64>,
    queue: VecDeque<u64>,
    online: bool,
    active: bool,
    closed: bool,
}

fn sender() -> MemberId {
    MemberId::from("desk".to_owned())
}

fn replay() -> Replay<State, State> {
    let actions: [(&str, Action<State>); 11] = [
        ("init", init),
        ("switchRole", switch_role),
        ("commit", commit),
        ("newOwner", new_owner),
        ("submit", submit),
        ("acknowledge", acknowledge),
        ("deliver", deliver),
        ("retire", retire),
        ("refuse", refuse),
        ("lateClose", late_close),
        ("restart", restart),
    ];
    Replay::new(State::default, State::clone, actions)
}

fn init(state: &mut State, _: &Picks) -> Result<()> {
    state.online = true;
    state.active = true;
    Ok(())
}

fn switch_role(state: &mut State, _: &Picks) -> Result<()> {
    state.active = !state.active;
    Ok(())
}

fn commit(state: &mut State, _: &Picks) -> Result<()> {
    state.issued += 1;
    state.outbox.push_back(state.issued);
    Ok(())
}

fn new_owner(state: &mut State, _: &Picks) -> Result<()> {
    let floor = accept(Channel::Issued, 0, state.issued).unwrap();
    apply(state, floor.number + 1);
    Ok(())
}

fn threads(number: u64) -> Notice {
    let cause = if matches!(number % 4, 1 | 2) {
        CloseCause::Completion
    } else {
        CloseCause::Removal
    };
    let change = if number % 2 == 1 {
        ThreadChange::Closed(cause)
    } else {
        ThreadChange::Reopened(cause)
    };
    Notice::Threads {
        opener: SpaceId::from("writer"),
        change,
    }
}

fn submit(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.active);
    let hub = MemberId::from("hub");
    let snapshot = Snapshot {
        machines: vec![(sender(), "Desk".into()), (hub.clone(), "Hub".into())],
        last: state.accepted,
        target: None,
    };
    let number = state.outbox[0];
    let id = NoticeId {
        sender: sender(),
        number,
    };
    match decide(snapshot, id, threads(number)) {
        Decision::Queue {
            cursor,
            held,
            recipients,
        } => {
            let Call::DeliverNotice { id, .. } = held.call else {
                anyhow::bail!("expected a queued notice");
            };
            ensure!(recipients == [hub]);
            state.accepted = cursor.number;
            state.queue.push_back(id.number);
        }
        Decision::Duplicate => {}
        _ => anyhow::bail!("the hub refused a member's broadcast"),
    }
    Ok(())
}

fn acknowledge(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.outbox.pop_front() == Some(state.accepted));
    Ok(())
}

fn apply(state: &mut State, number: u64) {
    if let Some(cursor) = accept(
        Channel::Applied(SpaceId::from("writer")),
        state.applied,
        number,
    ) {
        state.applied = cursor.number;
        state.closed = number % 2 == 1;
    }
}

fn deliver(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.online);
    apply(state, state.queue[0]);
    Ok(())
}

fn late_close(state: &mut State, _: &Picks) -> Result<()> {
    apply(state, 1);
    Ok(())
}

fn reply(state: &State, answer: Result<Reply>) -> Disposition {
    let id = NoticeId {
        sender: sender(),
        number: state.queue[0],
    };
    let notice = threads(id.number);
    disposition(&Call::DeliverNotice { id, notice }, answer)
}

fn retire(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(reply(state, Ok(Reply::Delivered)) == Disposition::Delivered);
    state.queue.pop_front();
    Ok(())
}

fn refuse(state: &mut State, _: &Picks) -> Result<()> {
    let result = reply(state, Err(anyhow::anyhow!("refused")));
    ensure!(matches!(result, Disposition::Refused(_)));
    state.queue.pop_front();
    Ok(())
}

fn restart(state: &mut State, _: &Picks) -> Result<()> {
    if !state.queue.is_empty() {
        let lost = crate::session::Unanswered("link ended".into());
        ensure!(reply(state, Err(lost.into())) == Disposition::Retry);
    }
    state.online = !state.online;
    Ok(())
}

#[cfg(test)]
mod tests;
