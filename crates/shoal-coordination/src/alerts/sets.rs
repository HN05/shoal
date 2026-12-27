//! An alert to the members of a set: one alert, which each member's space
//! receives, and which a machine that has members keeps a copy of under the
//! same number.
use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::alerts::{
    self, numbering, reporting,
    sharing::{self, OpenedCopy},
};
use shoal_daemon_base::callers::reach::Need;
use shoal_daemon_base::signals::Wake;
use shoal_ids::{delivery_ids::DeliveryId, member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::{AlertCopy, AlertRecipient, MissingSpace, Reached, ReachedSpace},
    files::NewFile,
    hub::{Member, routing::Queued},
    model::Located,
    protocol::{AlertMethod, Operation},
    space_names::SpaceSelector,
};
use shoal_store::{State, Write};

use super::sending::{Said, alert_down, reached_of, read_by, refusal};
use super::{NewAlert, Reader, Sent};
use crate::{
    Coordination,
    daemon::{Daemon, Records},
    follow_ups::FollowUps,
    model::Space,
    scope::Caller,
};

/// How long a set's alert waits for the hub to settle its number, which the
/// copies on other machines take.
const NUMBER_SETTLES_WITHIN: Duration = Duration::from_secs(5);

/// The members of a set that an alert goes to, by the machine that has them.
#[derive(Default)]
struct Members {
    here: Vec<Space>,
    elsewhere: BTreeMap<MemberId, MembersElsewhere>,
}

struct MembersElsewhere {
    machine: Member,
    spaces: Vec<ReachedSpace>,
}

impl Members {
    fn is_empty(&self) -> bool {
        self.here.is_empty() && self.elsewhere.is_empty()
    }

    fn add(&mut self, space: Located) {
        let reached = reached_of(&space);
        match space {
            Located::Here(space) => self.here.push(*space),
            Located::Elsewhere { machine, .. } => {
                let there = (self.elsewhere.entry(machine.id.clone())).or_insert_with(|| {
                    MembersElsewhere {
                        machine: *machine,
                        spaces: Vec::new(),
                    }
                });
                there.spaces.push(reached);
            }
        }
    }
}

impl Coordination {
    /// Send what `said` says from `caller` to the agent of each space
    /// `members` names but the caller's own, as one alert. A member it cannot
    /// send to leaves the others their alert.
    pub(super) async fn send_to_members(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        members: &[SpaceSelector],
        said: Said,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        let mut reached = Reached::default();
        let members = self.members(daemon, caller, members, &mut reached).await;
        if members.is_empty() {
            return Ok(Sent {
                reached,
                ..Sent::default()
            });
        }
        let whole_text = said.whole_text();
        let sender = self.sender(daemon, caller).await?;
        let alert = alert_down(&sender, said, &attachments)?;
        let opened = alert.clone();
        let place = (self.store)
            .write(move |tx| sharing::open(tx, &opened))
            .await?;
        let joining = NewAlert {
            joins: Some(place),
            ..alert.clone()
        };
        (self.queue_for_members(
            daemon,
            caller,
            members.here,
            &joining,
            &attachments,
            &mut reached,
        ))
        .await;
        let copied = Copied {
            place,
            message: whole_text,
            wake: alert.wakes,
        };
        let sending = match members.elsewhere.is_empty() {
            true => None,
            false => Some(self.claims.alert_copies(place).await?),
        };
        for there in members.elsewhere.into_values() {
            match attachments.is_empty() {
                true => {
                    (self.send_copy(daemon, caller, &copied, there, &mut reached)).await;
                }
                false => refuse(
                    &mut reached,
                    there.spaces,
                    &format!(
                        "machine {} cannot read files attached here; send it without them, or \
                         from that machine",
                        there.machine.name
                    ),
                ),
            }
        }
        let number = self.close(place).await?;
        drop(sending);
        let alerts = Vec::from_iter(number.filter(|_| reached.any()));
        if let Some(id) = caller.space_id.clone().unless_root()
            && !alerts.is_empty()
        {
            crate::events::record_alert(&self.store, &id, alert.message, alerts.clone()).await;
        }
        Ok(Sent {
            alerts,
            reached,
            ..Sent::default()
        })
    }

    /// Keep `copy` of an alert that says `message`, for the spaces `members`
    /// here. Each member it does not reach is reported, never an error, which
    /// would leave the sender not knowing whether a copy is kept.
    pub async fn keep_copy(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        copy: AlertCopy,
        members: Vec<SpaceId>,
        outgoing: super::Outgoing,
    ) -> Result<Sent> {
        let named: Vec<SpaceSelector> = members.iter().map(SpaceSelector::id).collect();
        let mut reached = Reached::default();
        let members = self.members(daemon, caller, &named, &mut reached).await;
        for there in members.elsewhere.into_values() {
            let left = format!("it moved to machine {}", there.machine.name);
            refuse(&mut reached, there.spaces, &left);
        }
        let sender = self.sender(daemon, caller).await?;
        let said = Said::plain(outgoing.message, outgoing.wake);
        let alert = alert_down(&sender, said, &[])?;
        let number = copy.number;
        let joining = (self.joining(daemon, &alert, members.here, &mut reached)).await;
        (self.keep_copy_for(daemon, alert, copy, joining, &mut reached)).await;
        Ok(Sent {
            alerts: vec![number],
            reached,
            ..Sent::default()
        })
    }

    /// `members` as each would receive `alert`; `reached` takes those it
    /// refuses.
    async fn joining(
        &self,
        daemon: &dyn Daemon,
        alert: &NewAlert,
        members: Vec<Space>,
        reached: &mut Reached,
    ) -> Vec<Joining> {
        let mut joining = Vec::new();
        for space in members {
            let member = super::sending::reached(&space);
            match self.read_in(daemon, &space.id, alert.clone()).await {
                Ok((reader, alert)) => joining.push(Joining {
                    reader,
                    received: ReachedSpace {
                        wakes: alert.wakes,
                        ..member
                    },
                }),
                Err(error) => reached.refused.push(refusal(member, format!("{error:#}"))),
            }
        }
        joining
    }

    /// Record `copy` of `alert` with its recipients `joining` in one
    /// transaction, adding each to `reached`: no recipient joins later, so
    /// the owner may take the copy for read once each of them read it.
    async fn keep_copy_for(
        &self,
        daemon: &dyn Daemon,
        alert: NewAlert,
        copy: AlertCopy,
        joining: Vec<Joining>,
        reached: &mut Reached,
    ) {
        let (number, records) = (copy.number, self.records.clone());
        let members: Vec<(SpaceId, bool)> = (joining.iter())
            .map(|member| (member.received.space.id.clone(), member.received.wakes))
            .collect();
        let kept = async {
            (self.settled(|state| !reporting::awaits_confirmation(state, number)))
                .await
                .with_context(|| held_number(number))?;
            (self.store)
                .write(move |tx| record_copy(tx, &*records, &alert, &copy, &members))
                .await
        };
        let took = match kept.await {
            Ok(CopyRecorded::For(took)) => took,
            Ok(CopyRecorded::Withdrawn) => return,
            Err(error) => {
                let refused = joining.into_iter().map(|member| member.received);
                return refuse(reached, refused.collect(), &format!("{error:#}"));
            }
        };
        if took.iter().any(Result::is_ok) {
            self.follow_up(daemon, FollowUps::wake(Wake::Messages))
                .await;
        }
        for (Joining { reader, received }, took) in joining.into_iter().zip(took) {
            match took {
                Ok(()) => read_by(reached, reader).push(received),
                Err(error) => reached.refused.push(refusal(received, error)),
            }
        }
    }

    /// The spaces of `named` but the caller's own that `caller` reaches, by
    /// machine. `reached` takes those no machine has and those it refuses.
    async fn members(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        named: &[SpaceSelector],
        reached: &mut Reached,
    ) -> Members {
        let mut members = Members::default();
        for member in named {
            let space = match daemon.spaces().space_anywhere(member).await {
                Ok(space) if *space.id() == caller.space_id => continue,
                Ok(space) => space,
                Err(error) => {
                    let missing = MissingSpace {
                        space: member.clone(),
                        error: format!("{error:#}"),
                    };
                    reached.missing.push(missing);
                    continue;
                }
            };
            match self.takes_alert(daemon, caller, &space).await {
                Ok(()) => members.add(space),
                Err(error) => {
                    let refused = refusal(reached_of(&space), format!("{error:#}"));
                    reached.refused.push(refused);
                }
            }
        }
        members
    }

    /// Fail unless `caller` reaches `space` and it is not being removed: its
    /// removal decides from the alerts it has.
    async fn takes_alert(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Located,
    ) -> Result<()> {
        let member = SpaceSelector::id(space.id());
        (self.reached_space(daemon, caller, &member, Need::Below)).await?;
        if let Located::Here(space) = space {
            ensure!(
                !daemon.spaces().being_removed(space),
                "{} is being removed and takes no alert",
                space.label()
            );
        }
        Ok(())
    }

    /// Queue `alert`, which joins the set's alert, for the agent of each of
    /// `members`, adding each to `reached`.
    async fn queue_for_members(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        members: Vec<Space>,
        alert: &NewAlert,
        attachments: &[NewFile],
        reached: &mut Reached,
    ) {
        for space in members {
            let member = super::sending::reached(&space);
            let files = attachments.to_vec();
            let queued = self.queue_down(daemon, caller, space, alert.clone(), files, reached);
            if let Err(error) = queued.await {
                reached.refused.push(refusal(member, format!("{error:#}")));
            }
        }
    }

    /// Have the machine that has the members `there` keep a copy of the alert
    /// for them, adding each to `reached`.
    async fn send_copy(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        copied: &Copied,
        there: MembersElsewhere,
        reached: &mut Reached,
    ) {
        let MembersElsewhere { machine, spaces } = there;
        let ids = spaces.iter().map(|space| space.space.id.clone()).collect();
        let copy = match self.copy_for(daemon, &machine, copied.place).await {
            Ok(copy) => copy,
            Err(error) => return refuse(reached, spaces, &format!("{error:#}")),
        };
        let operation = Operation::Alert(AlertMethod::SendCopy {
            copy,
            spaces: ids,
            message: copied.message.clone(),
            wake: copied.wake,
        });
        let answer = (daemon.relay()).ask_machine_or_hold(&machine, operation, caller);
        match answer.await.and_then(Sent::try_from) {
            Ok(sent) => {
                if !sent.reached.any() {
                    (self.returned_from(copied.place, machine.id, Vec::new())).await;
                }
                reached.add(sent.reached);
            }
            Err(error) if error.is::<Queued>() => {
                let held = spaces.into_iter().map(|space| ReachedSpace {
                    wakes: copied.wake,
                    ..space
                });
                reached.on_start.extend(held);
            }
            // The request may have arrived all the same, so a withdrawal
            // still asks that machine.
            Err(error) => refuse(reached, spaces, &format!("{error:#}")),
        }
    }

    /// The copy `machine` is to keep of the alert at `place`, once the hub
    /// settled its number, recorded as sent there.
    async fn copy_for(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        place: i64,
    ) -> Result<AlertCopy> {
        let view = daemon.hub().repositories_view().await?;
        let owner = view.context("this machine left its hub")?.machine;
        (self.settled(|state| {
            alerts::at_place(state, place).is_none_or(|kept| {
                numbering::numbered_by_hub(state) && !reporting::awaits_confirmation(state, kept.id)
            })
        }))
        .await
        .context("the hub has not confirmed the alert's number yet")?;
        let machine = machine.id.clone();
        (self.store)
            .write(move |tx| {
                let delivery = DeliveryId::generate();
                let (number, delivery) = sharing::send_to_machine(tx, place, &machine, delivery)?;
                Ok(AlertCopy {
                    number,
                    delivery,
                    owner,
                })
            })
            .await
    }

    /// Wait until `settled` holds of what this machine keeps of the hub's
    /// numbers, or fail once that takes too long.
    async fn settled(&self, settled: impl Fn(&State) -> bool) -> Result<()> {
        let mut changed = self.store.watch_records(reporting::interests());
        let waiting = async {
            while !settled(&self.store.state()) {
                changed.changed().await;
            }
        };
        Ok(tokio::time::timeout(NUMBER_SETTLES_WITHIN, waiting).await?)
    }

    /// Record that nobody on `machine` has the alert at `place` unread, and
    /// that `readers` there read it.
    pub(super) async fn returned_from(
        &self,
        place: i64,
        machine: MemberId,
        readers: Vec<AlertRecipient>,
    ) {
        let returned = (self.store).write(move |tx| {
            sharing::returned_from(tx, place, &machine, readers);
            Ok(())
        });
        if let Err(error) = returned.await {
            crate::log!("an alert's copies are still recorded as kept elsewhere: {error:#}");
        }
    }

    /// Delete the alert at `place` if nobody received it; else its number.
    async fn close(&self, place: i64) -> Result<Option<i64>> {
        (self.store)
            .write(move |tx| {
                sharing::close(tx, place);
                Ok(alerts::at_place(&tx.state(), place).map(|kept| kept.id))
            })
            .await
    }
}

/// What each machine's copy of the alert at `place` says.
struct Copied {
    place: i64,
    message: String,
    wake: bool,
}

/// A member here that a copy goes to, and when its agent reads the copy.
struct Joining {
    reader: Reader,
    received: ReachedSpace,
}

/// What became of a copy that came.
enum CopyRecorded {
    /// It is kept for the members it came for, in their order, but those
    /// that refused it.
    For(Vec<Result<(), String>>),
    Withdrawn,
}

/// Record `copy` of `alert` for each of `members`, whom it wakes as each
/// says, unless its delivery came before.
fn record_copy(
    tx: &Write<'_>,
    records: &dyn Records,
    alert: &NewAlert,
    copy: &AlertCopy,
    members: &[(SpaceId, bool)],
) -> Result<CopyRecorded> {
    let place = match sharing::open_copy(tx, alert, copy) {
        OpenedCopy::At(place) => place,
        OpenedCopy::Kept(number) => {
            let state = tx.state();
            let took = members.iter().map(|(member, _)| {
                (alerts::received(&state, number, Some(member)).map(|_| ()))
                    .ok_or_else(|| "it did not take the alert when it first came".to_owned())
            });
            return Ok(CopyRecorded::For(took.collect()));
        }
        OpenedCopy::NumberHeld => bail!(held_number(copy.number)),
        OpenedCopy::Withdrawn => return Ok(CopyRecorded::Withdrawn),
    };
    let took = members.iter().map(|(member, wakes)| {
        let joining = NewAlert {
            joins: Some(place),
            wakes: *wakes,
            ..alert.clone()
        };
        let queued = (records.alerts()).queue_alert_in(tx, member, &joining, false)?;
        Ok(queued.map(drop).map_err(|refused| refused.to_string()))
    });
    Ok(CopyRecorded::For(took.collect::<Result<_>>()?))
}

fn held_number(number: i64) -> String {
    let alert = shoal_protocol::alerts::selector(number);
    format!("an unread alert there is still numbered {alert}; send it again")
}

fn refuse(reached: &mut Reached, spaces: Vec<ReachedSpace>, error: &str) {
    let refused = spaces
        .into_iter()
        .map(|space| refusal(space, error.to_owned()));
    reached.refused.extend(refused);
}
