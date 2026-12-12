//! The hub's records of its pool: a record per pooled start, the only
//! record of its space, with its number, its grant, the task as it was
//! sent and when it entered the pool, and the receipts of the sends
//! machines made as callers.
use shoal_selectors::Selector;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::refusal::{Reason, Refusal};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::pool::{Grant, PoolEntry, PooledTask, PooledWork};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::members::record::HubMemberKind;
use crate::{
    kept_messages::{self, Kept},
    log,
    time::UnixTime,
};

shoal_store::stored_record! {
    /// A pooled task, with the number the pool holds for its space and the
    /// machine it is granted to.
    pub(crate) PoolKind(Pooled) kind hub_pool {
        const REFERENCES: &'static [Reference<Pooled>] = &[Reference::kind::<HubMemberKind>(
            "granted_to",
            |pooled| (pooled.grant.as_ref()).map(|grant| Key::new(grant.machine.as_str())),
            OnRemove::Refuse,
        )];
        const UNIQUE: &'static [Index<Pooled>] = &[BY_NUMBER];
        const INDEXES: &'static [Index<Pooled>] = &[GRANTED_TO];

        fn key(pooled: &Pooled) -> Key {
            Key::new(pooled.space_id.as_str())
        }

        fn space(pooled: &Pooled) -> Option<SpaceId> {
            Some(pooled.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PoolWriter;
    samples = tests::pooled();
}

shoal_store::stored_record! {
    /// A machine's send of a pooled task as its caller, until it confirms
    /// a claim of it.
    pub(crate) ReceiptKind(Receipt) kind hub_pool_receipts {
        const REFERENCES: &'static [Reference<Receipt>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |receipt| Some(Key::new(receipt.member_id.as_str())),
            OnRemove::Refuse,
        )];

        fn key(receipt: &Receipt) -> Key {
            receipt_key(&receipt.space_id, &receipt.member_id)
        }

        fn space(receipt: &Receipt) -> Option<SpaceId> {
            Some(receipt.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ReceiptWriter;
    samples = vec![Receipt {
        space_id: SpaceId::from("space-0".to_owned()),
        member_id: MemberId::from("laptop".to_owned()),
    }];
}

/// The pooled task that holds each number.
const BY_NUMBER: Index<Pooled> = Index {
    name: "by_number",
    key: |pooled| Some(Key::new(pooled.number.get().to_string())),
};

/// The pooled tasks granted to each machine.
const GRANTED_TO: Index<Pooled> = Index {
    name: "granted_to",
    key: |pooled| (pooled.grant.as_ref()).map(|grant| Key::new(grant.machine.as_str())),
};

/// What the pool keeps of a task.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Pooled {
    space_id: SpaceId,
    number: SpaceNumber,
    /// The machine that claimed it and has yet to confirm that it recorded
    /// the space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<Granted>,
    task: Kept,
    pooled_at: UnixTime,
    /// `shoal stop` keeps it from every claim until `shoal resume`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stopped: bool,
}

/// The machine a pooled task is granted to, and since when.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct Granted {
    machine: MemberId,
    at: UnixTime,
}

/// A receipt of a machine's send of the task of a space.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Receipt {
    space_id: SpaceId,
    member_id: MemberId,
}

fn receipt_key(space: &SpaceId, member: &MemberId) -> Key {
    Key::of(&[space.as_str(), member.as_str()])
}

impl Pooled {
    /// `task`, kept from `now` and ungranted.
    fn waiting(task: &PooledTask, now: UnixTime) -> Result<Self> {
        Ok(Self {
            space_id: task.space.clone(),
            number: task.number,
            grant: None,
            task: kept_messages::keep(task)?,
            pooled_at: now,
            stopped: false,
        })
    }

    /// Whether it is a hand-over's, whose space a machine still records:
    /// one another release kept counts as none.
    fn is_handover(&self) -> bool {
        (self.entry()).is_ok_and(|entry| entry.task.handover().is_some())
    }

    /// The entry of this task; refused when another release kept it.
    fn entry(&self) -> Result<PoolEntry> {
        Ok(PoolEntry {
            task: kept_messages::take(&self.task)?,
            pooled_at: self.pooled_at,
            grant: (self.grant.clone()).map(|Granted { machine, at }| Grant { machine, at }),
            stopped: self.stopped,
        })
    }
}

/// What became of a task sent to the pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Put {
    /// The pool keeps it from `now`, ungranted.
    Kept,
    /// Another machine than the sender claimed it, so the pool keeps the
    /// task it granted, or records the space now.
    Granted,
    /// The sender sent it before, and retries after a lost answer: the
    /// pool keeps what it has of it, if anything, as a cancel or a claim
    /// left it.
    Repeated,
}

impl Put {
    /// Whether the hub settles the assignees of the task's issues: a
    /// repeated send settles them again, since a crash may have cut off
    /// the settling of the send it repeats.
    pub(super) fn settles(self) -> bool {
        matches!(self, Self::Kept | Self::Repeated)
    }
}

/// Keep `task`, which `sender` sends, in the pool from `now`, ungranted, in
/// place of what the pool had of it, unless another machine than `sender`
/// claimed it or records its space. The task's number is the one the pool holds for it.
pub(super) fn put(
    tx: &Write<'_>,
    sender: &MemberId,
    task: &PooledTask,
    now: UnixTime,
) -> Result<Put> {
    let state = tx.state();
    if sent_before(&state, sender, &task.space) {
        return Ok(Put::Repeated);
    }
    let granted = granted_to(&state, &task.space).is_some_and(|granted| granted != sender);
    if granted || crate::directory::recorded_elsewhere(&state, sender, &task.space) {
        return Ok(Put::Granted);
    }
    ensure_issues_free(&state, task)?;
    keep(tx, sender, task, now)?;
    Ok(Put::Kept)
}

/// The spaces above `task`'s space, through pooled starts and the spaces
/// machines record alike.
fn line_above(state: &State, task: &PooledTask, entries: &[PoolEntry]) -> HashSet<SpaceId> {
    let mut parents: HashMap<SpaceId, Option<SpaceId>> = (entries.iter())
        .map(|entry| (entry.task.space.clone(), entry.task.parent.clone()))
        .collect();
    for listed in crate::directory::listed_spaces(state) {
        parents.insert(listed.space.id, listed.space.parent);
    }
    let mut line = HashSet::new();
    let mut above = task.parent.clone();
    while let Some(parent) = above.take() {
        if !line.insert(parent.clone()) {
            break;
        }
        above = parents.get(&parent).cloned().flatten();
    }
    line
}

/// Refuse a sole claim of an issue another pooled start works, besides one
/// above `task`'s space, as a machine refuses one its own spaces work. The
/// pool's transaction decides a race between two such starts, as the link's
/// transaction does on a machine.
fn ensure_issues_free(state: &State, task: &PooledTask) -> Result<()> {
    // A CI job works no issue.
    let PooledWork::Start { launch, .. } = &task.work else {
        return Ok(());
    };
    if !launch.claim.is_sole() || task.issues.is_empty() {
        return Ok(());
    }
    let entries = entries(state);
    let line = line_above(state, task, &entries);
    for issue in &task.issues {
        let workers: Vec<String> = (entries.iter())
            .filter(|entry| entry.task.space != task.space && !line.contains(&entry.task.space))
            .filter(|entry| entry.task.issues.contains(issue))
            .map(|entry| {
                format!(
                    "pooled space {} {}",
                    Selector::from(entry.task.number),
                    entry.task.name
                )
            })
            .collect();
        if !workers.is_empty() {
            let message = format!("{issue} is already worked by {}", workers.join(", "));
            return Err(Refusal::new(Reason::IssueWorked, message).into());
        }
    }
    Ok(())
}

/// Keep `task`, which `sender` sends, in the pool from `now`, ungranted,
/// with a receipt of the send.
fn keep(tx: &Write<'_>, sender: &MemberId, task: &PooledTask, now: UnixTime) -> Result<()> {
    tx.put(&PoolWriter::new(), Pooled::waiting(task, now)?);
    let receipt = Receipt {
        space_id: task.space.clone(),
        member_id: sender.clone(),
    };
    tx.put(&ReceiptWriter::new(), receipt);
    Ok(())
}

/// Whether `sender` sent the task of `space` before, since it last
/// confirmed a claim of it.
fn sent_before(state: &State, sender: &MemberId, space: &SpaceId) -> bool {
    state
        .get::<ReceiptKind>(&receipt_key(space, sender))
        .is_some()
}

/// Drop the receipt of what `member` sent of the task of `space`, which it
/// sends no more.
pub(super) fn forget_receipt(tx: &Write<'_>, space: &SpaceId, member: &MemberId) {
    tx.remove(&ReceiptWriter::new(), &receipt_key(space, member));
}

/// The machine the task of `space` is granted to; none while it waits
/// ungranted or the pool has none of it.
fn granted_to<'a>(state: &'a State, space: &SpaceId) -> Option<&'a MemberId> {
    let pooled = state.get::<PoolKind>(&Key::new(space.as_str()))?;
    pooled.grant.as_ref().map(|grant| &grant.machine)
}

/// Every pooled task, oldest in the pool first. A task another release
/// kept is left out, as the hub's other kept messages are.
pub(super) fn entries(state: &State) -> Vec<PoolEntry> {
    read_entries(state.all::<PoolKind>())
}

/// The pooled tasks whose space no machine has reported yet, which the
/// hub answers for and lists as its own. A hand-over's space is the record
/// of the machine it leaves until another imports it, so none is.
pub(super) fn unrecorded(state: &State) -> Vec<PoolEntry> {
    let listed = (crate::directory::listed_spaces(state).into_iter())
        .map(|listed| listed.space.id)
        .collect();
    let mut entries = entries(state);
    entries.retain(|entry| entry.task.handover().is_none());
    super::decide::unrecorded(entries, &listed)
}

/// The spaces whose pooled starts are granted to `machine` and not yet
/// confirmed.
pub(crate) fn granted_spaces(state: &State, machine: &MemberId) -> HashSet<SpaceId> {
    let granted = granted(state, machine);
    granted.into_iter().map(|entry| entry.task.space).collect()
}

/// The tasks granted to `machine`, oldest in the pool first.
pub(super) fn granted(state: &State, machine: &MemberId) -> Vec<PoolEntry> {
    read_entries(state.find::<PoolKind>(&GRANTED_TO, &Key::new(machine.as_str())))
}

/// The pooled task of `space`, if the pool has it.
pub(super) fn entry_of(state: &State, space: &SpaceId) -> Option<PoolEntry> {
    read_entries(state.get::<PoolKind>(&Key::new(space.as_str()))).pop()
}

/// The numbers the pool holds, with the spaces it holds them for. A
/// hand-over's space holds its number where a machine records it.
pub(crate) fn numbers(state: &State) -> impl Iterator<Item = (&SpaceId, SpaceNumber)> {
    (state.all::<PoolKind>())
        .filter(|pooled| !pooled.is_handover())
        .map(|pooled| (&pooled.space_id, pooled.number))
}

fn read_entries<'a>(pooled: impl IntoIterator<Item = &'a Pooled>) -> Vec<PoolEntry> {
    let mut entries = Vec::new();
    for pooled in pooled {
        let space = &pooled.space_id;
        match pooled.entry() {
            Ok(entry) => entries.push((entry.pooled_at, space.clone(), entry)),
            Err(error) => log!("hub: left out the pooled task of space {space}: {error:#}"),
        }
    }
    oldest_first(entries)
}

/// The items of `pooled` by when they entered the pool, then by space ID.
fn oldest_first<T>(mut pooled: Vec<(UnixTime, SpaceId, T)>) -> Vec<T> {
    pooled.sort_by(|(a_at, a, _), (b_at, b, _)| (a_at, a).cmp(&(b_at, b)));
    pooled.into_iter().map(|(.., item)| item).collect()
}

/// Grant `machine` the task of `space`, which only an ungranted task that
/// no stop holds takes, returning the task; none where it took no grant.
/// One already granted to `machine` comes back again, as after a lost
/// answer.
pub(super) fn claim(
    tx: &Write<'_>,
    space: &SpaceId,
    machine: &MemberId,
    now: UnixTime,
) -> Result<Option<PooledTask>> {
    let Some(mut pooled) = tx
        .state()
        .get::<PoolKind>(&Key::new(space.as_str()))
        .cloned()
    else {
        return Ok(None);
    };
    match &pooled.grant {
        Some(grant) if &grant.machine != machine => return Ok(None),
        Some(_) => {}
        None if pooled.stopped => return Ok(None),
        None => {
            pooled.grant = Some(Granted {
                machine: machine.clone(),
                at: now,
            });
        }
    }
    let task: Result<PooledTask> = kept_messages::take(&pooled.task);
    tx.put(&PoolWriter::new(), pooled);
    // The space follows its claimer from the grant on: the claimer's first
    // report, which may come before its confirmation, is no conflicting
    // copy. A hand-over's follows its winner as its import claims it.
    if task.as_ref().is_ok_and(|task| task.handover().is_none()) {
        crate::directory::claim_space(tx, machine, space)?;
    }
    task.map(Some)
}

/// Keep the hand-over `task` in the pool from `now`, ungranted, unless the
/// pool has a task of its space already. Its space's machine sends
/// nothing, so it keeps no receipt.
pub(crate) fn keep_handover(tx: &Write<'_>, task: &PooledTask, now: UnixTime) -> Result<()> {
    if tx
        .state()
        .get::<PoolKind>(&Key::new(task.space.as_str()))
        .is_none()
    {
        tx.put(&PoolWriter::new(), Pooled::waiting(task, now)?);
    }
    Ok(())
}

/// Whether the pool keeps a task of `space`.
pub(crate) fn pooled(state: &State, space: &SpaceId) -> bool {
    state.get::<PoolKind>(&Key::new(space.as_str())).is_some()
}

/// Take the hand-over's task of `space` out of the pool, granted or not,
/// returning whether the pool had one.
pub(crate) fn drop_handover(tx: &Write<'_>, space: &SpaceId) -> bool {
    let key = Key::new(space.as_str());
    let handover = (tx.state().get::<PoolKind>(&key)).is_some_and(Pooled::is_handover);
    if handover {
        tx.remove(&PoolWriter::new(), &key);
    }
    handover
}

/// Keep the CI job `task` in the pool from `now`, ungranted. No machine
/// sends a job as its caller, so it keeps no receipt.
pub(super) fn keep_job(tx: &Write<'_>, task: &PooledTask, now: UnixTime) -> Result<()> {
    tx.put(&PoolWriter::new(), Pooled::waiting(task, now)?);
    Ok(())
}

/// Withdraw the grant of the task of `space` from `machine`, returning
/// whether `machine` held it.
pub(super) fn ungrant(tx: &Write<'_>, space: &SpaceId, machine: &MemberId) -> bool {
    let state = tx.state();
    let Some(pooled) = state.get::<PoolKind>(&Key::new(space.as_str())) else {
        return false;
    };
    if !pooled
        .grant
        .as_ref()
        .is_some_and(|grant| &grant.machine == machine)
    {
        return false;
    }
    let mut pooled = pooled.clone();
    pooled.grant = None;
    tx.put(&PoolWriter::new(), pooled);
    true
}

/// Drop the task of `space` granted to `machine`. Where it `recorded` the
/// space, keep its number and claim for `machine` from this revision until
/// it lists the space, so no other space takes it meanwhile; a refused
/// start recorded nothing to keep a number for.
/// A CI job stays in the pool while the forge lists it, as
/// [`super::jobs::confirm`] settles it. Returns whether it dropped a
/// start's record.
pub(super) fn confirm(
    tx: &Write<'_>,
    space: &SpaceId,
    machine: &MemberId,
    recorded: bool,
) -> Result<bool> {
    if let Some(job) = super::jobs::records::of_space(&tx.state(), space) {
        return super::jobs::confirm(tx, job, machine, recorded).map(|()| false);
    }
    let key = Key::new(space.as_str());
    let number = (tx.state().get::<PoolKind>(&key))
        .filter(|pooled| {
            pooled
                .grant
                .as_ref()
                .is_some_and(|grant| &grant.machine == machine)
        })
        .map(|pooled| pooled.number);
    if number.is_some() {
        tx.remove(&PoolWriter::new(), &key);
    }
    match number {
        Some(number) if recorded => {
            crate::directory::keep_number_for_claim(tx, machine, space, number)?;
        }
        // A refused start leaves the space its grant claimed to no one.
        Some(_) => crate::directory::release_space_claim(tx, machine, space)?,
        None => {}
    }
    // A claimer that sent the start itself, as its caller, sends it no more.
    forget_receipt(tx, space, machine);
    Ok(number.is_some())
}

/// Keep `task` as the pool's record of its space holds it now, granted or
/// not.
pub(super) fn keep_task(tx: &Write<'_>, task: &PooledTask) -> Result<()> {
    let key = Key::new(task.space.as_str());
    if let Some(mut pooled) = tx.state().get::<PoolKind>(&key).cloned() {
        pooled.task = kept_messages::keep(task)?;
        tx.put(&PoolWriter::new(), pooled);
    }
    Ok(())
}

/// What a change to a pooled task found.
#[derive(Debug)]
pub(crate) enum Found {
    /// The pool has no task of the space.
    Absent,
    /// The task waited ungranted, as the change left it.
    Waiting(Box<PooledTask>),
    /// The task is granted to this machine, which keeps it as it was.
    Granted(MemberId),
}

/// Take the ungranted task of `space` out of the pool.
pub(super) fn take(tx: &Write<'_>, space: &SpaceId) -> Result<Found> {
    change(tx, space, |_| None)
}

/// Replace the ungranted task of `space` with what `change` makes of it,
/// or take it out of the pool where that is none.
pub(super) fn change(
    tx: &Write<'_>,
    space: &SpaceId,
    change: impl FnOnce(PooledTask) -> Option<PooledTask>,
) -> Result<Found> {
    let key = Key::new(space.as_str());
    let (mut pooled, entry) = match ungranted(&tx.state(), &key) {
        Ok(ungranted) => ungranted,
        Err(found) => return Ok(found),
    };
    let Some(task) = change(entry.task.clone()) else {
        tx.remove(&PoolWriter::new(), &key);
        return Ok(Found::Waiting(Box::new(entry.task)));
    };
    pooled.task = kept_messages::keep(&task)?;
    tx.put(&PoolWriter::new(), pooled);
    Ok(Found::Waiting(Box::new(task)))
}

/// Keep the ungranted task of `space` from every claim where `stopped`,
/// else offer it to the machines again.
pub(super) fn set_stopped(tx: &Write<'_>, space: &SpaceId, stopped: bool) -> Found {
    let (mut pooled, entry) = match ungranted(&tx.state(), &Key::new(space.as_str())) {
        Ok(ungranted) => ungranted,
        Err(found) => return found,
    };
    pooled.stopped = stopped;
    tx.put(&PoolWriter::new(), pooled);
    Found::Waiting(Box::new(entry.task))
}

/// The record of the ungranted task under `key`, with its entry; else what
/// a change finds instead.
fn ungranted(state: &State, key: &Key) -> Result<(Pooled, PoolEntry), Found> {
    let pooled = state.get::<PoolKind>(key).cloned().ok_or(Found::Absent)?;
    // As the pool lists none of a task another release kept.
    let entry = pooled.entry().map_err(|_| Found::Absent)?;
    match &entry.grant {
        Some(grant) => Err(Found::Granted(grant.machine.clone())),
        None => Ok((pooled, entry)),
    }
}

/// Take the task of `space` out of the pool, with the job record that goes
/// with it.
pub(super) fn remove(tx: &Write<'_>, space: &SpaceId) {
    tx.remove(&PoolWriter::new(), &Key::new(space.as_str()));
}

/// Keep the task of `space` as `release` wrote it, as an upgrade leaves
/// what an older release kept.
#[cfg(test)]
pub(super) fn keep_as_release(tx: &Write<'_>, space: &SpaceId, release: &str) {
    let key = Key::new(space.as_str());
    let mut pooled = tx.state().get::<PoolKind>(&key).cloned().unwrap();
    let task: PooledTask = kept_messages::take(&pooled.task).unwrap();
    pooled.task = kept_messages::kept_by(Some(release), &task);
    tx.put(&PoolWriter::new(), pooled);
}

/// Withdraw the grants of `member`, which left the hub or was revoked and
/// records none of their spaces from now on, and the run links its reports
/// gave. A CI job waits again as one its claimer gives back does, with the
/// run links reports gave meanwhile.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    super::jobs::forget_links(tx, member)?;
    for entry in granted(&tx.state(), member) {
        if entry.task.job().is_some() {
            super::jobs::unclaim(tx, member, &entry.task.space)?;
        }
    }
    let spaces: Vec<SpaceId> = (tx.state())
        .find::<PoolKind>(&GRANTED_TO, &Key::new(member.as_str()))
        .map(|pooled| pooled.space_id.clone())
        .collect();
    for space in spaces {
        ungrant(tx, &space, member);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
