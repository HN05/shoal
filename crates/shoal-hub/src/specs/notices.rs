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
        cursor::{Channel, Receipts, accept},
    },
    queue::delivery::{Disposition, disposition},
};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct State {
    issued: u64,
    accepted: u64,
    applied: u64,
    restored: u64,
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
    let actions: [(&str, Action<State>); 12] = [
        ("init", init),
        ("switchRole", switch_role),
        ("commit", commit),
        ("newOwner", new_owner),
        ("importSpace", import_space),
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
    let next = floor.number + 1;
    apply(state, next, change(next, CloseCause::Completion));
    Ok(())
}

fn import_space(state: &mut State, _: &Picks) -> Result<()> {
    let next = state.issued + 1;
    apply(state, next, ThreadChange::Reopened(CloseCause::Removal));
    Ok(())
}

fn change(number: u64, cause: CloseCause) -> ThreadChange {
    if number % 2 == 1 {
        ThreadChange::Closed(cause)
    } else {
        ThreadChange::Reopened(cause)
    }
}

fn queued_change(number: u64) -> ThreadChange {
    let cause = if matches!(number % 4, 1 | 2) {
        CloseCause::Completion
    } else {
        CloseCause::Removal
    };
    change(number, cause)
}

fn threads(number: u64) -> Notice {
    Notice::Threads {
        opener: SpaceId::from("writer"),
        change: queued_change(number),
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

fn apply(state: &mut State, number: u64, change: ThreadChange) {
    let receipts = Receipts {
        applied: state.applied,
        restored: state.restored,
    };
    let Some(cursor) = receipts.take(&SpaceId::from("writer"), number, change) else {
        return;
    };
    match cursor.channel {
        Channel::Restored(_) => state.restored = cursor.number,
        Channel::Applied(_) => state.applied = cursor.number,
        _ => panic!("expected a thread receipt"),
    }
    if change != ThreadChange::Reopened(CloseCause::Removal) || number <= state.issued {
        state.closed = matches!(change, ThreadChange::Closed(_));
    }
}

fn deliver(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.online);
    let number = state.queue[0];
    apply(state, number, queued_change(number));
    Ok(())
}

fn late_close(state: &mut State, _: &Picks) -> Result<()> {
    apply(state, 1, queued_change(1));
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
