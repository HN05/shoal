use shoal_selectors::Selector;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::refusal::{Reason, Refusal};
use shoal_ids::{
    bid_ids::BidId,
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::pool::{Grant, PoolEntry, PooledTask, PooledWork};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::decide::Followed;
use crate::members::record::HubMemberKind;
use crate::{
    kept_messages::{self, Kept},
    log,
    time::UnixTime,
};

shoal_store::stored_record! {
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

const BY_NUMBER: Index<Pooled> = Index {
    name: "by_number",
    key: |pooled| Some(Key::new(pooled.number.get().to_string())),
};

const GRANTED_TO: Index<Pooled> = Index {
    name: "granted_to",
    key: |pooled| (pooled.grant.as_ref()).map(|grant| Key::new(grant.machine.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Pooled {
    space_id: SpaceId,
    number: SpaceNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<Granted>,
    task: Kept,
    pooled_at: UnixTime,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stopped: bool,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct Granted {
    machine: MemberId,
    at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bid: Option<BidId>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Receipt {
    space_id: SpaceId,
    member_id: MemberId,
}

fn receipt_key(space: &SpaceId, member: &MemberId) -> Key {
    Key::of(&[space.as_str(), member.as_str()])
}

impl Pooled {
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

    fn is_handover(&self) -> bool {
        (self.entry()).is_ok_and(|entry| entry.task.handover().is_some())
    }

    fn entry(&self) -> Result<PoolEntry> {
        Ok(PoolEntry {
            task: kept_messages::take(&self.task)?,
            pooled_at: self.pooled_at,
            grant: (self.grant.clone()).map(|Granted { machine, at, bid }| Grant {
                machine,
                at,
                bid,
            }),
            stopped: self.stopped,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Put {
    Kept,
    Granted,
    /// A retry after a lost answer.
    Repeated,
}

impl Put {
    /// A repeated send settles them again, since a crash may have cut off
    /// the settling of the send it repeats.
    pub(super) fn settles(self) -> bool {
        matches!(self, Self::Kept | Self::Repeated)
    }
}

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

fn line_above(state: &State, task: &PooledTask, entries: &[PoolEntry]) -> HashSet<SpaceId> {
    let mut parents: HashMap<SpaceId, SpaceId> = (entries.iter())
        .map(|entry| (entry.task.space.clone(), entry.task.parent.clone()))
        .collect();
    for listed in crate::directory::listed_spaces(state) {
        parents.insert(listed.space.id, listed.space.parent);
    }
    let mut line = HashSet::new();
    let mut above = Some(&task.parent);
    while let Some(parent) = above {
        if !line.insert(parent.clone()) {
            break;
        }
        above = parents.get(parent);
    }
    line
}

/// The pool's transaction decides a race between two such starts, as the link's
/// transaction does on a machine.
fn ensure_issues_free(state: &State, task: &PooledTask) -> Result<()> {
    // A CI job works no issue.
    let PooledWork::Start { launch, .. } = &task.work else {
        return Ok(());
    };
    if !launch.claim.is_sole() || (task.issues.is_empty() && task.planning.is_none()) {
        return Ok(());
    }
    let entries = entries(state);
    let line = line_above(state, task, &entries);
    for issue in task.issues.iter().chain(&task.planning) {
        let workers: Vec<String> = (entries.iter())
            .filter(|entry| entry.task.space != task.space && !line.contains(&entry.task.space))
            .filter(|entry| {
                if task.planning.as_ref() == Some(issue) {
                    entry.task.planning.as_ref() == Some(issue)
                } else {
                    entry.task.issues.contains(issue)
                }
            })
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

fn keep(tx: &Write<'_>, sender: &MemberId, task: &PooledTask, now: UnixTime) -> Result<()> {
    tx.put(&PoolWriter::new(), Pooled::waiting(task, now)?);
    let receipt = Receipt {
        space_id: task.space.clone(),
        member_id: sender.clone(),
    };
    tx.put(&ReceiptWriter::new(), receipt);
    Ok(())
}

fn sent_before(state: &State, sender: &MemberId, space: &SpaceId) -> bool {
    state
        .get::<ReceiptKind>(&receipt_key(space, sender))
        .is_some()
}

pub(super) fn forget_receipt(tx: &Write<'_>, space: &SpaceId, member: &MemberId) {
    tx.remove(&ReceiptWriter::new(), &receipt_key(space, member));
}

fn granted_to<'a>(state: &'a State, space: &SpaceId) -> Option<&'a MemberId> {
    let pooled = state.get::<PoolKind>(&Key::new(space.as_str()))?;
    pooled.grant.as_ref().map(|grant| &grant.machine)
}

/// Reads leave these rows out without a word, since they stay in the store
/// and reads repeat. This release reads every row it writes, so one look as
/// the daemon starts finds them all.
pub(super) fn log_unreadable(state: &State) {
    for pooled in state.all::<PoolKind>() {
        if let Err(error) = pooled.entry() {
            let space = &pooled.space_id;
            log!("hub: left out the pooled task of space {space}: {error:#}");
        }
    }
}

/// A task another release kept is left out, as the hub's other kept
/// messages are.
pub(super) fn entries(state: &State) -> Vec<PoolEntry> {
    read_entries(state.all::<PoolKind>())
}

pub(super) fn unrecorded(state: &State) -> Vec<PoolEntry> {
    let listed = (crate::directory::listed_spaces(state).into_iter())
        .map(|listed| listed.space.id)
        .collect();
    let mut entries = entries(state);
    entries.retain(|entry| entry.task.handover().is_none());
    super::decide::unrecorded(entries, &listed)
}

pub(crate) fn granted_spaces(state: &State, machine: &MemberId) -> HashSet<SpaceId> {
    let granted = granted(state, machine);
    granted.into_iter().map(|entry| entry.task.space).collect()
}

pub(super) fn granted(state: &State, machine: &MemberId) -> Vec<PoolEntry> {
    read_entries(state.find::<PoolKind>(&GRANTED_TO, &Key::new(machine.as_str())))
}

pub(super) fn entry_of(state: &State, space: &SpaceId) -> Option<PoolEntry> {
    read_entries(state.get::<PoolKind>(&Key::new(space.as_str()))).pop()
}

pub(crate) fn numbers(state: &State) -> impl Iterator<Item = (&SpaceId, SpaceNumber)> {
    (state.all::<PoolKind>())
        .filter(|pooled| !pooled.is_handover())
        .map(|pooled| (&pooled.space_id, pooled.number))
}

fn read_entries<'a>(pooled: impl IntoIterator<Item = &'a Pooled>) -> Vec<PoolEntry> {
    let entries = (pooled.into_iter())
        .filter_map(|pooled| {
            let entry = pooled.entry().ok()?;
            Some((entry.pooled_at, pooled.space_id.clone(), entry))
        })
        .collect();
    oldest_first(entries)
}

fn oldest_first<T>(mut pooled: Vec<(UnixTime, SpaceId, T)>) -> Vec<T> {
    pooled.sort_by(|(a_at, a, _), (b_at, b, _)| (a_at, a).cmp(&(b_at, b)));
    pooled.into_iter().map(|(.., item)| item).collect()
}

#[cfg(test)]
pub(super) fn claim(
    tx: &Write<'_>,
    space: &SpaceId,
    machine: &MemberId,
    now: UnixTime,
) -> Result<Option<PooledTask>> {
    claim_at(tx, space, (machine, None), 0, now)
}

pub(super) fn claim_at(
    tx: &Write<'_>,
    space: &SpaceId,
    (machine, bid): (&MemberId, Option<&BidId>),
    revision: u64,
    now: UnixTime,
) -> Result<Option<PooledTask>> {
    let Some(mut pooled) = tx
        .state()
        .get::<PoolKind>(&Key::new(space.as_str()))
        .cloned()
    else {
        return Ok(None);
    };
    let task: PooledTask = kept_messages::take(&pooled.task)?;
    match &pooled.grant {
        Some(grant) if &grant.machine != machine => return Ok(None),
        Some(_) => {}
        None if pooled.stopped || task.blocker_revision() != revision => return Ok(None),
        None if !runs_following(&tx.state(), &task, machine) => return Ok(None),
        None => {
            pooled.grant = Some(Granted {
                machine: machine.clone(),
                at: now,
                bid: bid.cloned(),
            });
        }
    }
    tx.put(&PoolWriter::new(), pooled);
    // The space follows its claimer from the grant on: the claimer's first
    // report, which may come before its confirmation, is no conflicting
    // copy. A hand-over's follows its winner as its import claims it.
    if task.handover().is_none() {
        crate::directory::claim_space(tx, machine, space)?;
    }
    Ok(Some(task))
}

/// Record on the granted `task` that the user asked for it at once.
pub(super) fn ask_at_once(tx: &Write<'_>, mut task: PooledTask) -> Result<PooledTask> {
    if let PooledWork::Start { asked_at_once, .. } = &mut task.work {
        *asked_at_once = true;
        keep_task(tx, &task)?;
    }
    Ok(task)
}

/// Whether `machine` may run `task` by the space it follows, which the
/// pool names by ID, as the hub's records in `state` say where that space
/// runs now: its source may have moved since the hub offered the start.
fn runs_following(state: &State, task: &PooledTask, machine: &MemberId) -> bool {
    let source = task.follows().and_then(SpaceSelector::given_id);
    let followed = source.map(|source| followed_in(state, source));
    super::decide::runs_following(followed.as_ref(), machine)
}

/// Where the space `id` stands in the hub's records: on the machine that
/// holds it, else in the pool, else on the machine that claimed it before
/// its first report, else nowhere.
fn followed_in(state: &State, id: &SpaceId) -> Followed {
    if let Some(holder) = crate::directory::records::holder(state, id) {
        return Followed::On(holder);
    }
    if state.get::<PoolKind>(&Key::new(id.as_str())).is_some() {
        return Followed::Pooled;
    }
    match crate::directory::space_claims::claimant(state, id) {
        Some(claimant) => Followed::On(claimant),
        None => Followed::Gone,
    }
}

/// Its space's machine sends nothing, so it keeps no receipt.
pub(crate) fn keep_handover(tx: &Write<'_>, task: &PooledTask, now: UnixTime) -> Result<()> {
    let key = Key::new(task.space.as_str());
    if tx.state().get::<PoolKind>(&key).is_none() {
        tx.put(&PoolWriter::new(), Pooled::waiting(task, now)?);
    }
    Ok(())
}

pub(crate) fn pooled(state: &State, space: &SpaceId) -> bool {
    state.get::<PoolKind>(&Key::new(space.as_str())).is_some()
}

/// Returns whether the pool had the hand-over's task, granted or not.
pub(crate) fn drop_handover(tx: &Write<'_>, space: &SpaceId) -> bool {
    let key = Key::new(space.as_str());
    let handover = (tx.state().get::<PoolKind>(&key)).is_some_and(Pooled::is_handover);
    if handover {
        tx.remove(&PoolWriter::new(), &key);
    }
    handover
}

/// No machine
/// sends a job as its caller, so it keeps no receipt.
pub(super) fn keep_job(tx: &Write<'_>, task: &PooledTask, now: UnixTime) -> Result<()> {
    tx.put(&PoolWriter::new(), Pooled::waiting(task, now)?);
    Ok(())
}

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

/// Whether the hub's grant of `space` is the one it gave `machine` for `bid`,
/// or for no bid, so a delayed word about an earlier grant ends no later one.
pub(super) fn grants_to(
    state: &State,
    space: &SpaceId,
    (machine, bid): (&MemberId, Option<&BidId>),
) -> bool {
    let pooled = state.get::<PoolKind>(&Key::new(space.as_str()));
    (pooled.and_then(|pooled| pooled.grant.as_ref()))
        .is_some_and(|grant| &grant.machine == machine && grant.bid.as_ref() == bid)
}

/// Put the task of `space`, which `machine` won with `bid` and did not
/// start, back in the pool under its space and number.
pub(super) fn give_back(
    tx: &Write<'_>,
    space: &SpaceId,
    (machine, bid): (&MemberId, Option<&BidId>),
) -> Result<()> {
    let state = tx.state();
    if !grants_to(&state, space, (machine, bid)) {
        return Ok(());
    }
    if super::jobs::records::of_space(&state, space).is_some() {
        return super::jobs::unclaim(tx, machine, space);
    }
    // Its hand-over's record says where such a space goes.
    let handover =
        (state.get::<PoolKind>(&Key::new(space.as_str()))).is_some_and(Pooled::is_handover);
    if !handover && ungrant(tx, space, machine) {
        crate::directory::release_space_claim(tx, machine, space)?;
    }
    Ok(())
}

/// Offer the hand-over of `space`, which `machine` won without room for it,
/// to every machine again.
pub(crate) fn offer_handover_again(tx: &Write<'_>, space: &SpaceId, machine: &MemberId) {
    let pooled = tx
        .state()
        .get::<PoolKind>(&Key::new(space.as_str()))
        .cloned();
    if pooled.is_some_and(|pooled| pooled.is_handover()) {
        ungrant(tx, space, machine);
    }
}

/// The number and claim stay with `machine` until it lists the space, so no
/// other space takes them meanwhile.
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

pub(super) fn keep_task(tx: &Write<'_>, task: &PooledTask) -> Result<()> {
    let key = Key::new(task.space.as_str());
    if let Some(mut pooled) = tx.state().get::<PoolKind>(&key).cloned() {
        pooled.task = kept_messages::keep(task)?;
        tx.put(&PoolWriter::new(), pooled);
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) enum Found {
    Absent,
    Waiting(Box<PooledTask>),
    Granted(MemberId),
}

pub(super) fn take(tx: &Write<'_>, space: &SpaceId) -> Result<Found> {
    change(tx, space, |_| Ok(None))
}

pub(super) fn change(
    tx: &Write<'_>,
    space: &SpaceId,
    change: impl FnOnce(PooledTask) -> Result<Option<PooledTask>>,
) -> Result<Found> {
    let key = Key::new(space.as_str());
    let (mut pooled, entry) = match ungranted(&tx.state(), &key) {
        Ok(ungranted) => ungranted,
        Err(found) => return Ok(found),
    };
    let Some(task) = change(entry.task.clone())? else {
        tx.remove(&PoolWriter::new(), &key);
        return Ok(Found::Waiting(Box::new(entry.task)));
    };
    pooled.task = kept_messages::keep(&task)?;
    tx.put(&PoolWriter::new(), pooled);
    Ok(Found::Waiting(Box::new(task)))
}

pub(super) fn set_stopped(tx: &Write<'_>, space: &SpaceId, stopped: bool) -> Found {
    let (mut pooled, entry) = match ungranted(&tx.state(), &Key::new(space.as_str())) {
        Ok(ungranted) => ungranted,
        Err(found) => return found,
    };
    pooled.stopped = stopped;
    tx.put(&PoolWriter::new(), pooled);
    Found::Waiting(Box::new(entry.task))
}

fn ungranted(state: &State, key: &Key) -> Result<(Pooled, PoolEntry), Found> {
    let pooled = state.get::<PoolKind>(key).cloned().ok_or(Found::Absent)?;
    // As the pool lists none of a task another release kept.
    let entry = pooled.entry().map_err(|_| Found::Absent)?;
    match &entry.grant {
        Some(grant) => Err(Found::Granted(grant.machine.clone())),
        None => Ok((pooled, entry)),
    }
}

pub(super) fn remove(tx: &Write<'_>, space: &SpaceId) {
    tx.remove(&PoolWriter::new(), &Key::new(space.as_str()));
}

#[cfg(test)]
pub(super) fn keep_as_release(tx: &Write<'_>, space: &SpaceId, release: &str) {
    let key = Key::new(space.as_str());
    let mut pooled = tx.state().get::<PoolKind>(&key).cloned().unwrap();
    let task: PooledTask = kept_messages::take(&pooled.task).unwrap();
    pooled.task = kept_messages::kept_by(Some(release), &task);
    tx.put(&PoolWriter::new(), pooled);
}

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
