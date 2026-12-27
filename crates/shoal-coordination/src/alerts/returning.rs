//! Telling the machine that numbers an alert once nobody here has its copy
//! unread, so that machine knows who read it and may let the number go.
use std::time::Duration;

use anyhow::{Result, ensure};
use backon::ExponentialBuilder;
use shoal_daemon_base::alerts::{self, reporting, sharing};
use shoal_ids::{delivery_ids::DeliveryId, member_ids::MemberId};
use shoal_protocol::{
    alerts::AlertRecipient,
    hub::{Member, directory::HubView, routing::Queued},
    protocol::{AlertMethod, Operation},
};
use shoal_store::State;

use super::withdrawal::taken_from;
use crate::{Coordination, daemon::Daemon, log, scope::Caller};

/// A copy that nobody here has unread.
struct Returned {
    owner: MemberId,
    delivery: DeliveryId,
    read_by: Vec<AlertRecipient>,
}

impl Coordination {
    /// Return each copy here to its owner once nobody has it unread, retrying
    /// until the owner or the hub has taken it.
    pub async fn keep_returning_copies(&self, daemon: &dyn Daemon) {
        let mut changed = self.store.watch_records(reporting::interests());
        let mut delays = shoal_retry::Delays::new(retries());
        loop {
            if self.return_copies(daemon).await {
                delays.reset();
                changed.changed().await;
                continue;
            }
            tokio::select! {
                _ = changed.changed() => {}
                () = tokio::time::sleep(delays.take()) => {}
            }
        }
    }

    /// Whether every copy that nobody here has unread was returned.
    async fn return_copies(&self, daemon: &dyn Daemon) -> bool {
        let copies = to_return(&self.store.state());
        if copies.is_empty() {
            return true;
        }
        let view = match daemon.hub().repositories_view().await {
            Ok(view) => view,
            Err(error) => {
                log!("alerts' read copies are returned later: {error:#}");
                return false;
            }
        };
        let mut all = true;
        for copy in copies {
            if let Err(error) = self.return_copy(daemon, view.as_ref(), copy).await {
                log!("an alert's read copy is returned later: {error:#}");
                all = false;
            }
        }
        all
    }

    /// Return `copy` to its owner. One that left this machine's network, or
    /// whose network this machine left, awaits nothing.
    async fn return_copy(
        &self,
        daemon: &dyn Daemon,
        view: Option<&HubView>,
        copy: Returned,
    ) -> Result<()> {
        let delivery = copy.delivery.clone();
        let owner = view.and_then(|view| {
            let mut listed = view.directory.machines.iter();
            Some((view, listed.find(|machine| machine.id == copy.owner)?))
        });
        if let Some((view, owner)) = owner {
            tell_owner(daemon, owner, view.machine.clone(), copy).await?;
        }
        (self.store)
            .write(move |tx| {
                sharing::copy_returned(tx, &delivery);
                Ok(())
            })
            .await
    }

    /// Record that nobody on `machine` has its copy of the alert that this
    /// machine sent by `delivery` unread, and that `readers` there read it.
    pub async fn take_returned_copy(
        &self,
        caller: &Caller,
        delivery: DeliveryId,
        machine: MemberId,
        readers: Vec<AlertRecipient>,
    ) -> Result<()> {
        ensure!(
            caller.space_id.is_root(),
            "only the machine that keeps an alert's copy returns it"
        );
        let sent = sharing::sent_under(&self.store.state(), &delivery).map(|kept| kept.seq);
        let Some(place) = sent else {
            return Ok(());
        };
        // A set's alert may lack recipients while it is sent.
        let _returning = self.claims.alert_copies(place).await?;
        (self.store)
            .write(move |tx| {
                sharing::returned_from(tx, place, &machine, readers);
                Ok(())
            })
            .await
    }
}

fn to_return(state: &State) -> Vec<Returned> {
    let copies = sharing::copies_to_return(state).into_iter();
    copies
        .filter_map(|copy| {
            let (owner, delivery) = copy.awaited_copy()?;
            let receipts = alerts::receipts(state, copy.id);
            Some(Returned {
                owner: owner.clone(),
                delivery: delivery.clone(),
                read_by: taken_from(state, &receipts).read_by,
            })
        })
        .collect()
}

/// Tell `owner`, or the hub that holds it until `owner` connects, that nobody
/// on this machine, `here`, has `copy` unread.
async fn tell_owner(
    daemon: &dyn Daemon,
    owner: &Member,
    here: MemberId,
    copy: Returned,
) -> Result<()> {
    let operation = Operation::Alert(AlertMethod::ReturnCopy {
        delivery: copy.delivery,
        machine: here,
        read_by: copy.read_by,
    });
    let asked = (daemon.relay()).ask_machine_or_hold(owner, operation, Caller::root());
    match asked.await {
        Err(error) if !error.is::<Queued>() => Err(error),
        Ok(_) | Err(_) => Ok(()),
    }
}

/// The hub link may take a while to open after the daemon starts.
fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(5))
        .with_max_delay(Duration::from_secs(10 * 60))
        .with_jitter()
}
