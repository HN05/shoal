//! Taking an alert back from each recipient that has not read it, on every
//! machine that keeps it.
use anyhow::{Context as _, Result, anyhow, ensure};
use shoal_daemon_base::alerts::{self, Kept, Received, sharing};
use shoal_ids::{delivery_ids::DeliveryId, member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::{
        AlertRecipient, MarkedAlert, ShownAlert, TakenBack, UnreachedMachine, Withdrawn, selector,
    },
    hub::{Machine, Member, routing::Queued},
    protocol::{AlertMethod, Operation},
    space_names::SpaceSelector,
};
use shoal_store::{State, Write};

use super::{Sender, departures::Network};
use crate::{Coordination, daemon::Daemon, scope::Caller};

impl Coordination {
    /// Withdraw the alert `id` for each recipient that has not read it, or
    /// for the one that `recipient` or `shown` names. Whoever read it keeps
    /// it; a correction follows it.
    pub async fn withdraw_alert(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        recipient: Option<&SpaceSelector>,
        id: i64,
        shown: Option<ShownAlert>,
    ) -> Result<Withdrawn> {
        match (shown, recipient) {
            (Some(shown), _) => self.withdraw_shown(daemon, caller, id, shown).await,
            (None, Some(recipient)) => self.withdraw_from(daemon, caller, id, recipient).await,
            (None, None) => self.withdraw_from_all(daemon, caller, id).await,
        }
    }

    async fn withdraw_shown(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: i64,
        shown: ShownAlert,
    ) -> Result<Withdrawn> {
        if let Some(machine) = shown.machine.clone() {
            let shown = ShownAlert {
                machine: None,
                ..shown
            };
            return withdraw_elsewhere(daemon, &machine, id, Some(shown), caller).await;
        }
        if let Some(space) = &shown.space {
            super::listed_here(daemon, space).await?;
        }
        let taking = Taking {
            sender: caller.space_id.clone().unless_root(),
            from: Whom::One {
                recipient: shown.space,
                seq: Some(shown.seq),
            },
        };
        self.store.write(move |tx| taking.withdraw(tx, id)).await
    }

    /// A recipient another machine has refuses it here, which sends the
    /// request on to that machine, where the alert is.
    async fn withdraw_from(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: i64,
        recipient: &SpaceSelector,
    ) -> Result<Withdrawn> {
        let recipient = daemon.spaces().select_space_id(recipient).await?;
        let taking = Taking {
            sender: caller.space_id.clone().unless_root(),
            from: Whom::One {
                recipient: recipient.unless_root(),
                seq: None,
            },
        };
        self.store.write(move |tx| taking.withdraw(tx, id)).await
    }

    async fn withdraw_from_all(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: i64,
    ) -> Result<Withdrawn> {
        if let Some(machine) = self.numbered_elsewhere(&self.store.state(), id)? {
            return withdraw_elsewhere(daemon, &machine, id, None, caller).await;
        }
        let taking = Taking {
            sender: caller.space_id.clone().unless_root(),
            from: Whom::All,
        };
        let place = taking.sent(&self.store.state(), id)?.seq;
        let _withdrawing = self.claims.alert_copies(place).await?;
        let kept = taking.sent(&self.store.state(), id)?.clone();
        let mut taken = (self.store)
            .write(move |tx| Ok(taking.take_all(tx, MarkedAlert { id, seq: place })))
            .await?;
        taken.read_by.extend_from_slice(kept.read_elsewhere());
        let mut withdrawn = Withdrawn {
            id,
            message: kept.message().to_owned(),
            taken,
            waiting: Vec::new(),
            unreached: Vec::new(),
        };
        let left = (self.withdraw_copies(daemon, caller, &kept, &mut withdrawn)).await;
        let nobody_unread = !withdrawn.taken.any()
            && withdrawn.waiting.is_empty()
            && withdrawn.unreached.is_empty();
        ensure!(!(nobody_unread && left), nobody_left(id));
        ensure!(!nobody_unread, already_read(id));
        Ok(withdrawn)
    }

    /// Have each machine that may have the alert `kept` unread take its copy
    /// back, adding what becomes of it to `withdrawn`. Whether one of them
    /// left the network, which takes nothing back.
    async fn withdraw_copies(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        kept: &Kept,
        withdrawn: &mut Withdrawn,
    ) -> bool {
        let Some((delivery, machines)) =
            (kept.sent_elsewhere()).filter(|(_, machines)| !machines.is_empty())
        else {
            return false;
        };
        let network = Network::read(daemon).await;
        let mut left = false;
        for id in machines {
            let found = network.as_ref().map(|network| network.machine(id));
            let (machine, asked) = match found {
                Ok(Some(member)) => (
                    Machine::from(member),
                    withdraw_copy(daemon, caller, member, delivery).await,
                ),
                Ok(None) => {
                    left = true;
                    (self.returned_from(kept.seq, id.clone(), Vec::new())).await;
                    continue;
                }
                Err(error) => (
                    Machine::from(&Member::unlisted(id.clone())),
                    Err(anyhow!("{error:#}")),
                ),
            };
            if let Some(readers) = settle(withdrawn, machine, asked) {
                (self.returned_from(kept.seq, id.clone(), readers)).await;
            }
        }
        left
    }

    /// Take back the copy that comes by `delivery` from each recipient here
    /// that has not read it. A copy that comes later reaches nobody.
    pub async fn withdraw_kept_copy(
        &self,
        caller: &Caller,
        delivery: DeliveryId,
    ) -> Result<TakenBack> {
        let taking = Taking {
            sender: caller.space_id.clone().unless_root(),
            from: Whom::All,
        };
        (self.store)
            .write(move |tx| {
                let state = tx.state();
                let copy = sharing::copy_of(&state, &delivery);
                let kept = match copy {
                    Some(copy) => {
                        taking.ensure_sent(copy)?;
                        Some(MarkedAlert {
                            id: copy.id,
                            seq: copy.seq,
                        })
                    }
                    None => None,
                };
                sharing::withdraw_copy(tx, delivery);
                let Some(copy) = kept else {
                    return Ok(TakenBack::default());
                };
                Ok(taking.take_all(tx, copy))
            })
            .await
    }

    /// The other machine that numbers the alert `id`, which withdraws it: the
    /// one that sent a copy here, or the one that keeps an alert to the user.
    /// None while an alert numbered here needs the number.
    fn numbered_elsewhere(&self, state: &State, id: i64) -> Result<Option<MemberId>> {
        let here = alerts::get(state, id);
        if let Some(owner) = here.and_then(Kept::owner) {
            return Ok(Some(owner.clone()));
        }
        if here.is_some_and(|kept| sharing::holds_number(state, kept)) {
            return Ok(None);
        }
        let Some(alert) = self.notifications.copy(id) else {
            return Ok(None);
        };
        if here.is_some() && alert.read {
            return Ok(None);
        }
        let Some(machine) = alert.machine else {
            return Ok(None);
        };
        ensure!(!alert.read, already_read(id));
        Ok(Some(machine.id))
    }
}

/// Add what `machine` answered to `withdrawn`. Once it keeps no unread copy,
/// or will keep none when it connects, those there known to have read it.
fn settle(
    withdrawn: &mut Withdrawn,
    machine: Machine,
    asked: Result<TakenBack>,
) -> Option<Vec<AlertRecipient>> {
    match asked {
        Ok(taken) => {
            let readers = taken.read_by.clone();
            withdrawn.taken.add(taken);
            Some(readers)
        }
        Err(error) if error.is::<Queued>() => {
            withdrawn.waiting.push(machine);
            Some(Vec::new())
        }
        Err(error) => {
            let error = format!("{error:#}");
            withdrawn
                .unreached
                .push(UnreachedMachine { machine, error });
            None
        }
    }
}

async fn withdraw_copy(
    daemon: &dyn Daemon,
    caller: &Caller,
    machine: &Member,
    delivery: &DeliveryId,
) -> Result<TakenBack> {
    let operation = Operation::Alert(AlertMethod::WithdrawCopy {
        delivery: delivery.clone(),
    });
    let answer = (daemon.relay()).ask_machine_or_hold(machine, operation, caller);
    TakenBack::try_from(answer.await?)
}

async fn withdraw_elsewhere(
    daemon: &dyn Daemon,
    machine: &MemberId,
    id: i64,
    shown: Option<ShownAlert>,
    caller: &Caller,
) -> Result<Withdrawn> {
    let withdraw = AlertMethod::WithdrawAlert {
        id,
        shown,
        space: None,
        from: None,
    };
    let operation = Operation::Alert(withdraw);
    let answer = daemon.relay().ask_member(machine, operation, caller);
    Withdrawn::try_from(answer.await?)
}

fn already_read(id: i64) -> String {
    let alert = selector(id);
    format!("alert {alert} was already read; send a correction with shoal send")
}

fn nobody_left(id: i64) -> String {
    let alert = selector(id);
    format!("whoever has yet to read alert {alert} is on a machine that left the network")
}

/// Whose alert a withdrawal takes back, and from whom.
struct Taking {
    /// None for the user.
    sender: Option<SpaceId>,
    from: Whom,
}

enum Whom {
    All,
    One {
        /// None for the user.
        recipient: Option<SpaceId>,
        seq: Option<i64>,
    },
}

impl Taking {
    /// The alert `id`, which the sender sent, to the recipient named.
    fn sent<'s>(&self, state: &'s State, id: i64) -> Result<&'s Kept> {
        let kept = alerts::get(state, id).filter(|kept| {
            self.ensure_sent(kept).is_ok()
                && match &self.from {
                    Whom::All => true,
                    Whom::One { recipient, seq } => {
                        seq.is_none_or(|seq| kept.seq == seq)
                            && alerts::received(state, id, recipient.as_ref()).is_some()
                    }
                }
        });
        kept.with_context(|| not_sent(id))
    }

    fn ensure_sent(&self, kept: &Kept) -> Result<()> {
        let sender = match self.sender {
            Some(_) => Sender::Space,
            None => Sender::User,
        };
        ensure!(
            kept.sender == sender && kept.space_id == self.sender,
            not_sent(kept.id)
        );
        Ok(())
    }

    /// Take the alert `id` back here; fails when all whom it names read it.
    fn withdraw(self, tx: &Write<'_>, id: i64) -> Result<Withdrawn> {
        let state = tx.state();
        let kept = self.sent(&state, id)?;
        let marked = MarkedAlert { id, seq: kept.seq };
        let taken = match &self.from {
            Whom::All => self.take_all(tx, marked),
            Whom::One { recipient, .. } => take_one(tx, marked, recipient.as_ref()),
        };
        ensure!(taken.any(), already_read(id));
        Ok(Withdrawn {
            id,
            message: kept.message().to_owned(),
            taken,
            waiting: Vec::new(),
            unreached: Vec::new(),
        })
    }

    fn take_all(&self, tx: &Write<'_>, alert: MarkedAlert) -> TakenBack {
        let state = tx.state();
        let taken = taken_from(&state, &alerts::receipts(&state, alert.id));
        alerts::retract_unread(tx, alert);
        taken
    }
}

fn take_one(tx: &Write<'_>, alert: MarkedAlert, recipient: Option<&SpaceId>) -> TakenBack {
    let state = tx.state();
    let received = alerts::received(&state, alert.id, recipient);
    let taken = taken_from(&state, received.as_slice());
    alerts::retract_unread_of(tx, alert, recipient);
    taken
}

/// Whom of those who `received` an alert its withdrawal takes it from.
pub(super) fn taken_from(state: &State, received: &[Received<'_>]) -> TakenBack {
    let mut taken = TakenBack::default();
    for received in received {
        let space: Option<AlertRecipient> = alerts::shown_alert(state, received).recipient;
        match (space, received.read) {
            (Some(space), false) => taken.spaces.push(space),
            (Some(space), true) => taken.read_by.push(space),
            (None, read) => taken.user = !read,
        }
    }
    taken
}

fn not_sent(id: i64) -> String {
    format!("you sent no alert {}", selector(id))
}
