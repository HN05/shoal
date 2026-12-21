use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    link::{Call, Reply},
    notices::{CompletionNotice, Notice, NoticeId, ThreadChange},
};
use std::collections::VecDeque;

use crate::{
    notices::{
        admission::{Decision, Snapshot, decide},
        history::{Channel, Receipts, accept, next_number},
        provisional::Provisional,
        reservations::{plan, translated_order, with_local_ids},
    },
    queue::delivery::{Disposition, disposition},
};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct State {
    provisional: Vec<u64>,
    issued: u64,
    through: u64,
    returned: u64,
    accepted: u64,
    applied: u64,
    restored: u64,
    outbox: VecDeque<u64>,
    queue: VecDeque<u64>,
    online: bool,
    active: bool,
    deferred: bool,
    closed: bool,
}

fn sender() -> MemberId {
    MemberId::from("desk".to_owned())
}

fn replay() -> Replay<State, State> {
    let actions: [(&str, Action<State>); 21] = [
        ("init", init),
        ("switchRole", switch_role),
        ("commit", commit),
        ("newOwner", new_owner),
        ("returnSpace", return_space),
        ("importSpace", import_space),
        ("importHere", import_here),
        ("removeAfterMove", remove_after_move),
        ("restoreOffline", restore_offline),
        ("reserveBeforeUndo", reserve_before_undo),
        ("joinAfterUndo", join_after_undo),
        ("releasePredecessor", release_predecessor),
        ("restoreBeforeRemoval", restore_before_removal),
        ("restoreAfterMove", restore_after_move),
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
    if state.through > 0 && state.returned == 0 && (!state.online || !state.provisional.is_empty())
    {
        state.provisional.push(state.issued);
    } else {
        state.outbox.push_back(state.issued);
    }
    Ok(())
}

fn new_owner(state: &mut State, _: &Picks) -> Result<()> {
    let floor = accept(Channel::Issued, 0, state.issued).unwrap();
    let next = floor.number + 1;
    state.through = state.issued;
    apply(state, next, completion(next));
    Ok(())
}

fn return_space(state: &mut State, _: &Picks) -> Result<()> {
    let next = state.applied;
    let late = state.issued;
    state.returned = late;
    state.provisional.retain(|&number| {
        let id = NoticeId {
            sender: sender(),
            number,
        };
        !crate::notices::sequence::superseded_deferred(&id, &[])
    });
    let decision = |number| match completion(number) {
        ThreadChange::Completed => CompletionNotice::Completed(number),
        _ => CompletionNotice::Undone(number),
    };
    apply(state, late, completion(late));
    if crate::notices::sequence::superseded(late, Some(decision(late)), Some(decision(next))) {
        state.applied = 0;
    }
    apply(state, next, completion(next));
    Ok(())
}

fn remove_after_move(state: &mut State, _: &Picks) -> Result<()> {
    let removal = ThreadChange::Removed {
        completion: Some(CompletionNotice::Undone(state.issued)),
    };
    let next = state.issued + 1;
    let mut steps = removal.ordered(next);
    let (undo, change) = steps.next().unwrap();
    apply_step(state, undo, change);
    ensure!(!state.closed && state.applied == state.issued);
    let (number, change) = steps.next().unwrap();
    apply_step(state, number, change);
    Ok(())
}

fn restore_before_removal(state: &mut State, _: &Picks) -> Result<()> {
    let removal = state.issued + 1;
    let reported = accept(Channel::Issued, state.issued, removal).unwrap();
    apply(state, reported.number + 1, ThreadChange::Restored);
    apply(state, removal, queued_change(removal));
    Ok(())
}

fn join_after_undo(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.deferred && state.online);
    state.deferred = false;
    let opener = SpaceId::from("writer");
    let id = |number| NoticeId {
        sender: sender(),
        number,
    };
    let inherited = [(opener.clone(), vec![id(1), id(2)])].into();
    let departing = (3..=4).map(|number| (opener.clone(), id(number)));
    let mut pending = with_local_ids(inherited, departing);
    let mut ids = pending.remove(&opener).unwrap();
    ids.push(NoticeId {
        sender: MemberId::from("new"),
        number: 5,
    });
    let pending = ids.into_iter().map(|id| (id, 0)).collect();
    let assigned = plan(state.applied, pending, false)?.assigned;
    let order = |number| translated_order(number, &assigned).unwrap();
    apply(state, order(3), ThreadChange::Restored);
    apply(state, order(5), ThreadChange::Undone);
    apply(state, order(2), ThreadChange::Completed);
    Ok(())
}

fn pending_changes(orders: &[u64]) -> Vec<(NoticeId, u64)> {
    orders
        .iter()
        .enumerate()
        .map(|(index, &order)| {
            (
                NoticeId {
                    sender: sender(),
                    number: index as u64 + 1,
                },
                order,
            )
        })
        .collect()
}

fn release_predecessor(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.deferred && state.online);
    let mut provisional = Provisional {
        completion: Some(CompletionNotice::Completed(state.applied)),
        ..Default::default()
    };
    ensure!(provisional.take_completion() == Some(ThreadChange::Completed));
    ensure!(provisional.take_completion().is_none());
    let export = plan(state.applied, pending_changes(&[0, 0]), false)?;
    let imported = next_number(export.floor)?;
    apply(state, imported, ThreadChange::Restored);
    let mut pending = export.assigned;
    pending.push((
        NoticeId {
            sender: sender(),
            number: 3,
        },
        0,
    ));
    let released = plan(imported, pending, true)?;
    let [(_, restore), (_, completion)] = released.assigned.as_slice() else {
        anyhow::bail!("the refused restore must release only the reserved prefix")
    };
    check_waiting_opener(imported)?;
    state.deferred = false;
    apply(state, *restore, ThreadChange::Restored);
    apply(state, *completion, ThreadChange::Completed);
    Ok(())
}

fn reserve_before_undo(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.deferred && state.online);
    state.deferred = false;
    let inherited = plan(state.applied, pending_changes(&[0, 0]), false)?;
    let undo = next_number(inherited.floor)?;
    let retry = plan(undo, inherited.assigned, false)?;
    let [(_, restore), (_, completed)] = retry.assigned.as_slice() else {
        anyhow::bail!("the hub must keep both inherited orders")
    };
    apply(state, *restore, ThreadChange::Restored);
    apply(state, undo, ThreadChange::Undone);
    apply(state, *completed, ThreadChange::Completed);
    Ok(())
}

fn restore_offline(state: &mut State, picks: &Picks) -> Result<()> {
    remove_after_move(state, picks)?;
    state.deferred = true;
    Ok(())
}

fn restore_after_move(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.deferred && state.online);
    state.deferred = false;
    let observed = accept(Channel::Issued, state.issued, state.applied).unwrap();
    apply(state, observed.number + 1, ThreadChange::Restored);
    Ok(())
}

fn import_here(state: &mut State, picks: &Picks) -> Result<()> {
    import_space(state, picks)?;
    let number = state.issued;
    apply(state, number, completion(number));
    Ok(())
}

fn import_space(state: &mut State, _: &Picks) -> Result<()> {
    let next = state.issued + 1;
    apply(state, next, ThreadChange::Restored);
    Ok(())
}

fn completion(number: u64) -> ThreadChange {
    if number % 2 == 1 {
        ThreadChange::Completed
    } else {
        ThreadChange::Undone
    }
}

fn queued_change(number: u64) -> ThreadChange {
    match number % 4 {
        0 => ThreadChange::Restored,
        3 => ThreadChange::Removed {
            completion: Some(CompletionNotice::Undone(number - 1)),
        },
        _ => completion(number),
    }
}

fn threads(number: u64) -> Notice {
    Notice::Threads {
        order: None,
        opener: SpaceId::from("writer"),
        change: queued_change(number),
    }
}

fn submit(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.active);
    let hub = MemberId::from("hub");
    let number = state.outbox[0];
    let active = (state.through > 0 && state.returned == 0).then_some(state.through);
    let ranges = [(state.through, state.returned)];
    let cutoff = crate::notices::ownership::rejected_after(active, &ranges, Some(number));
    let snapshot = Snapshot {
        machines: vec![(sender(), "Desk".into()), (hub.clone(), "Hub".into())],
        last: state.accepted,
        target: None,
        former_owner: cutoff.map(|through| crate::notices::ownership::FormerOwner {
            through,
            issued: Some(number),
        }),
    };
    let id = NoticeId {
        sender: sender(),
        number,
    };
    match decide(snapshot, id, threads(number)) {
        Decision::Queue {
            accepted,
            held,
            recipients,
        } => {
            let Call::DeliverNotice { id, .. } = held.call else {
                anyhow::bail!("expected a queued notice");
            };
            ensure!(recipients == [hub]);
            state.accepted = accepted.number;
            state.queue.push_back(id.number);
        }
        Decision::Superseded(accepted) => state.accepted = accepted.number,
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
    for (number, step) in change.ordered(number) {
        apply_step(state, number, step);
    }
}

fn apply_step(state: &mut State, number: u64, change: ThreadChange) {
    let receipts = Receipts {
        applied: state.applied,
        restored: state.restored,
    };
    let Some(receipt) = receipts.take(&SpaceId::from("writer"), number, change) else {
        return;
    };
    match receipt.channel {
        Channel::Restored(_) => state.restored = receipt.number,
        Channel::Applied(_) => state.applied = receipt.number,
        _ => panic!("expected a thread receipt"),
    }
    if change != ThreadChange::Restored || number <= state.issued || state.applied % 4 == 3 {
        state.closed = matches!(
            change,
            ThreadChange::Completed | ThreadChange::Removed { .. }
        );
    }
}

fn check_waiting_opener(number: u64) -> Result<()> {
    let held = |space: &str| Call::DeliverNotice {
        id: NoticeId {
            sender: sender(),
            number,
        },
        notice: Notice::Threads {
            opener: SpaceId::from(space),
            order: None,
            change: ThreadChange::Restored,
        },
    };
    let Disposition::WaitForOrder(opener) = disposition(&held("writer"), Ok(Reply::RetryNotice))
    else {
        anyhow::bail!("expected a retry for the opener");
    };
    let waiting = std::collections::HashSet::from([opener]);
    ensure!(crate::queue::waits_for_order(&held("writer"), &waiting));
    ensure!(!crate::queue::waits_for_order(&held("other"), &waiting));
    Ok(())
}

fn deliver(state: &mut State, _: &Picks) -> Result<()> {
    ensure!(state.online);
    if state.deferred {
        check_waiting_opener(state.queue[0])?;
        return Ok(());
    }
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
