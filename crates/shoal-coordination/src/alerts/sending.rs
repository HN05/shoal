use crate::{Coordination, daemon::Daemon};
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::callers::reach::Need;
use shoal_store::Write;

use super::{About, Alert, NewAlert, Reader, Sender, Sent};
use crate::{
    model::Space,
    scope::{Caller, Requester},
};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::files::{FileSource, NewFile, SentFile};
use shoal_protocol::references::{Mention, WrittenIn};
use shoal_protocol::{
    alerts::{AlertKind, MissingSpace, Reached, ReachedSpace, Recipient, RefusedSpace, ShownAlert},
    hub::{Member, routing::Queued},
    model::Located,
    protocol::{AlertMethod, AlertTarget, Operation},
    space_names::SpaceSelector,
};

/// A party's alert, which waits for its recipients' next activity unless
/// it `wake`s.
pub struct Outgoing {
    pub message: String,
    pub written_in: WrittenIn,
    pub attachments: Vec<NewFile>,
    pub wake: bool,
}

impl Outgoing {
    /// `message` alone, written here, which waits for its recipients' next
    /// activity.
    pub fn text(message: String) -> Self {
        Self {
            message,
            written_in: WrittenIn::HERE,
            attachments: Vec::new(),
            wake: false,
        }
    }
}

#[derive(Clone)]
struct Said {
    message: String,
    mentions: Vec<Mention>,
    wake: bool,
}

impl Said {
    /// The message with each reference in plain text by whole selectors,
    /// for a machine that cannot resolve them where they were written.
    fn whole_text(&self) -> String {
        shoal_protocol::references::rendered_mentions(&self.message, &self.mentions)
    }
}

struct AlertElsewhere<'a> {
    space: &'a SpaceId,
    machine: &'a Member,
    message: String,
    attachments: Vec<NewFile>,
    wake: bool,
}

impl Coordination {
    async fn said(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        written_in: &WrittenIn,
        message: String,
        wake: bool,
    ) -> Result<Said> {
        let mentions = self.mentions(daemon, caller, written_in, &message).await?;
        Ok(Said {
            message,
            mentions,
            wake,
        })
    }

    pub async fn send_alert(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: AlertTarget,
        outgoing: Outgoing,
    ) -> Result<Sent> {
        super::ensure_tells(&self.store.state(), &caller.space_id)?;
        let Outgoing {
            message,
            written_in,
            attachments,
            wake,
        } = outgoing;
        match to {
            AlertTarget::Up => {
                ensure!(
                    caller.has_space_above(),
                    "the user has no space above; name a space to send to"
                );
                let said = self.said(daemon, caller, &written_in, message, wake);
                self.send_up(daemon, caller, said.await?, attachments).await
            }
            AlertTarget::Space { space } => {
                let said = self.said(daemon, caller, &written_in, message, wake);
                (self.send_space_said(daemon, caller, &space, said.await?, attachments)).await
            }
            AlertTarget::Spaces { spaces } => {
                let said = self.said(daemon, caller, &written_in, message, wake);
                (self.send_to_members(daemon, caller, &spaces, said.await?, attachments)).await
            }
        }
    }

    /// Send what `said` says from `caller` to the agent of each space
    /// `members` names but the caller's own. A member it cannot send to
    /// leaves the others their alert, and one being removed takes none,
    /// since its removal decides from the alerts it has.
    async fn send_to_members(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        members: &[SpaceSelector],
        said: Said,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        let mut sent = Sent::default();
        for member in members {
            let space = match daemon.spaces().space_anywhere(member).await {
                Ok(space) if *space.id() == caller.space_id => continue,
                Ok(space) => space,
                Err(error) => {
                    let missing = MissingSpace {
                        space: member.clone(),
                        error: format!("{error:#}"),
                    };
                    sent.reached.missing.push(missing);
                    continue;
                }
            };
            let member = SpaceSelector::id(space.id());
            let one = async {
                (self.reached_space(daemon, caller, &member, Need::Below)).await?;
                if let Located::Here(space) = &space {
                    ensure!(
                        !daemon.spaces().being_removed(space),
                        "{} is being removed and takes no alert",
                        space.label()
                    );
                }
                let (said, files) = (said.clone(), attachments.clone());
                self.send_space_said(daemon, caller, &member, said, files)
                    .await
            };
            match one.await {
                Ok(one) => sent.add(one),
                Err(error) if error.is::<Queued>() => {
                    let held = ReachedSpace {
                        wakes: said.wake,
                        ..reached_of(&space)
                    };
                    sent.reached.on_start.push(held)
                }
                Err(error) => {
                    let refused = refusal(reached_of(&space), format!("{error:#}"));
                    sent.reached.refused.push(refused);
                }
            }
        }
        Ok(sent)
    }

    /// A message to the user is one line, since it may show as a terminal
    /// notification.
    async fn send_up(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        said: Said,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        let Said {
            message,
            mentions,
            wake,
        } = said;
        if !message.is_empty() || attachments.is_empty() {
            crate::validate::message(&message)?;
        }
        shoal_protocol::files::check_sent(&attachments)?;
        let space = daemon
            .spaces()
            .space(&SpaceSelector::id(&caller.space_id))
            .await?;
        let about = About::space(&space.name, &space.id);
        let (id, text) = (space.id.clone(), message.clone());
        let sent = (send_with_files(
            daemon,
            &space,
            FileSource::Alert,
            &text,
            attachments,
            caller,
            |files| async move {
                let alert = NewAlert {
                    references: mentions,
                    ..sent_alert(about, message, &files).waking(wake)
                };
                self.record_sent(daemon, alert).await
            },
        ))
        .await?;
        crate::events::record_alert(&self.store, &id, text, sent.alerts.clone()).await;
        Ok(sent)
    }

    /// Send `message` from `caller` to the agent of the space `selector`
    /// names, waking it, as `shoal send --wake` does.
    pub async fn send_space_message(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        message: String,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        let said = self.said(daemon, caller, &WrittenIn::HERE, message, true);
        let said = said.await?;
        self.send_space_said(daemon, caller, selector, said, attachments)
            .await
    }

    /// Send what `said` says from `caller` to the agent of the space
    /// `selector` names.
    async fn send_space_said(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        said: Said,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        // Its sender's reach was checked, and it may be a space of another
        // machine that forwarded the alert here.
        if let Located::Elsewhere { space, machine } =
            daemon.spaces().space_anywhere(selector).await?
        {
            let alert = AlertElsewhere {
                space: &space.space.id,
                machine: &machine,
                message: said.whole_text(),
                attachments,
                wake: said.wake,
            };
            return self.send_elsewhere(daemon, caller, alert).await;
        }
        self.send_down(daemon, caller, selector, said, attachments)
            .await
    }

    async fn send_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        alert: AlertElsewhere<'_>,
    ) -> Result<Sent> {
        let operation = Operation::Alert(AlertMethod::SendAlert {
            to: AlertTarget::Space {
                space: SpaceSelector::id(alert.space),
            },
            from: None,
            written_in: WrittenIn::PlainText,
            message: alert.message,
            attachments: alert.attachments,
            wake: alert.wake,
        });
        let answer = daemon
            .relay()
            .ask_machine_or_hold(alert.machine, operation, caller);
        Sent::try_from(answer.await?)
    }

    /// Send what `said` says to the agent of the space `selector` names on
    /// this machine.
    async fn send_down(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        said: Said,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        let space = daemon.spaces().space(selector).await?;
        let reader = Self::reader(&daemon.agents().own_agents().await?, &space.id);
        let said = waking_first_turn(daemon, &space.id, reader, said).await;
        let sender = self.sender(daemon, caller).await?;
        let (message, wakes) = (said.message.clone(), said.wake);
        let alert =
            (self.send_to(daemon, space.clone(), &sender, said, attachments, caller)).await?;
        let mut sent = Sent {
            alerts: vec![alert],
            ..Sent::default()
        };
        let reached = ReachedSpace {
            wakes,
            ..reached(&space)
        };
        read_by(&mut sent.reached, reader).push(reached);
        if let Some(id) = caller.space_id.clone().unless_root() {
            crate::events::record_alert(&self.store, &id, message, vec![alert]).await;
        }
        Ok(sent)
    }

    async fn send_to(
        &self,
        daemon: &dyn Daemon,
        space: Space,
        sender: &(Sender, About),
        said: Said,
        attachments: Vec<NewFile>,
        caller: &Caller,
    ) -> Result<i64> {
        if !said.message.is_empty() || attachments.is_empty() {
            crate::validate::agent_message(&said.message)?;
        }
        let id = space.id.clone();
        let alert = NewAlert {
            sender: sender.0,
            references: said.mentions,
            wakes: said.wake,
            ..NewAlert::shoal(AlertKind::Message, sender.1.clone(), said.message)
        };
        if attachments.is_empty() {
            return daemon.messages().queue_alert(&id, alert, false).await;
        }
        (daemon
            .files()
            .queue_with_files(space, alert, attachments, caller))
        .await
    }

    pub async fn scope_alert_target(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: &mut AlertTarget,
    ) -> Result<()> {
        match to {
            AlertTarget::Space { space } => {
                let id = (self.reached_space(daemon, caller, space, Need::Below)).await?;
                *space = SpaceSelector::id(&id);
            }
            // Sending checks each member, refusing those it does not reach.
            AlertTarget::Up | AlertTarget::Spaces { .. } => {}
        }
        Ok(())
    }

    /// A caller another machine vouches for names its space by its ID alone,
    /// since this machine does not keep that space.
    pub async fn sender(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<(Sender, About)> {
        let Some(id) = caller.space_id.clone().unless_root() else {
            return Ok((Sender::User, About::default()));
        };
        let about = match daemon.spaces().find_space(&id).await? {
            Some(space) => About::space(&space.name, &space.id),
            None => About {
                id: Some(id),
                ..About::default()
            },
        };
        Ok((Sender::Space, about))
    }

    /// A read alert stays; a correction follows it.
    pub async fn withdraw_alert(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        recipient: Option<&SpaceSelector>,
        id: i64,
        shown: Option<ShownAlert>,
    ) -> Result<Alert> {
        match shown {
            Some(shown) => self.withdraw_shown(daemon, caller, id, shown).await,
            None => self.withdraw_numbered(daemon, caller, recipient, id).await,
        }
    }

    async fn withdraw_shown(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: i64,
        shown: ShownAlert,
    ) -> Result<Alert> {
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
        let withdrawn = Withdrawn {
            id,
            seq: Some(shown.seq),
            sender: caller.space_id.clone().unless_root(),
            recipient: shown.space,
        };
        self.store.write(move |tx| withdrawn.delete(tx)).await
    }

    /// A recipient another machine has refuses it here, which sends the
    /// request on to that machine, where the alert is.
    async fn withdraw_numbered(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        recipient: Option<&SpaceSelector>,
        id: i64,
    ) -> Result<Alert> {
        let recipient = match recipient {
            Some(recipient) => Some(daemon.spaces().select_space_id(recipient).await?),
            None => None,
        };
        if recipient.is_none()
            && let Some(withdrawn) = self.withdraw_kept_elsewhere(daemon, caller, id).await?
        {
            return Ok(withdrawn);
        }
        let withdrawn = Withdrawn {
            id,
            seq: None,
            sender: caller.space_id.clone().unless_root(),
            recipient,
        };
        self.store.write(move |tx| withdrawn.delete(tx)).await
    }
}

async fn withdraw_elsewhere(
    daemon: &dyn Daemon,
    machine: &MemberId,
    id: i64,
    shown: Option<ShownAlert>,
    caller: &Caller,
) -> Result<Alert> {
    let withdraw = AlertMethod::WithdrawAlert {
        id,
        shown,
        space: None,
        from: None,
    };
    let operation = Operation::Alert(withdraw);
    Alert::try_from(
        daemon
            .relay()
            .ask_member(machine, operation, caller)
            .await?,
    )
}

pub fn sent_alert(about: About, message: String, files: &[SentFile]) -> NewAlert {
    let alert = NewAlert {
        sender: Sender::Space,
        ..NewAlert::shoal(AlertKind::Message, about, message)
    };
    alert.with_files(files)
}

impl Coordination {
    async fn withdraw_kept_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: i64,
    ) -> Result<Option<Alert>> {
        if shoal_daemon_base::alerts::unread(&self.store.state(), id) {
            return Ok(None);
        }
        let Some(alert) = self.notifications.copy(id) else {
            return Ok(None);
        };
        let here = shoal_daemon_base::alerts::exists(&self.store.state(), id);
        if here && alert.read {
            return Ok(None);
        }
        let Some(machine) = &alert.machine else {
            return Ok(None);
        };
        ensure!(
            !alert.read,
            "alert {} was already read; send a correction with shoal send",
            shoal_protocol::alerts::selector(id)
        );
        withdraw_elsewhere(daemon, &machine.id, id, None, caller)
            .await
            .map(Some)
    }
}

struct Withdrawn {
    id: i64,
    seq: Option<i64>,
    /// None for the user.
    sender: Option<SpaceId>,
    /// None for the user.
    recipient: Option<SpaceId>,
}

impl Withdrawn {
    fn delete(self, tx: &Write<'_>) -> Result<Alert> {
        let Self {
            id,
            seq,
            sender: space,
            recipient,
        } = self;
        let sender = match space {
            Some(_) => Sender::Space,
            None => Sender::User,
        };
        let state = tx.state();
        let kept = shoal_daemon_base::alerts::get(&state, id).filter(|kept| {
            kept.sender == sender
                && kept.space_id == space
                && recipient.as_ref().is_none_or(|to| kept.recipient_id == *to)
                && seq.is_none_or(|seq| kept.seq == seq)
        });
        let kept = kept.with_context(|| {
            format!("you sent no alert {}", shoal_protocol::alerts::selector(id))
        })?;
        ensure!(
            !kept.read,
            "alert {} was already read; send a correction with shoal send",
            shoal_protocol::alerts::selector(id)
        );
        let [alert] = super::shown(&tx.read(), [kept])?
            .try_into()
            .expect("one alert shows as one");
        shoal_daemon_base::alerts::retract_unread(
            tx,
            shoal_protocol::alerts::MarkedAlert::of(&alert),
        );
        Ok(alert)
    }
}

/// What `said` says to the space `id`, whose agent `reader` names, waking
/// an agent that has taken no turn: no later activity of its own would carry
/// the alert, so it starts the agent's first turn.
async fn waking_first_turn(daemon: &dyn Daemon, id: &SpaceId, reader: Reader, said: Said) -> Said {
    let first_turn = reader != Reader::Nobody && daemon.agents().takes_first_turn(id).await;
    Said {
        wake: said.wake || first_turn,
        ..said
    }
}

/// The spaces of `reached` whose agents read an alert as `reader` does.
fn read_by(reached: &mut Reached, reader: Reader) -> &mut Vec<ReachedSpace> {
    match reader {
        Reader::Now => &mut reached.now,
        Reader::OnStart => &mut reached.on_start,
        Reader::Nobody => &mut reached.without_agent,
    }
}

fn reached(space: &Space) -> ReachedSpace {
    ReachedSpace {
        space: recipient(space),
        worktree: space.worktree().is_some(),
        wakes: false,
    }
}

/// A space of this machine or another, as an alert's outcome names it.
fn reached_of(space: &Located) -> ReachedSpace {
    match space {
        Located::Here(space) => reached(space),
        Located::Elsewhere { space, .. } => ReachedSpace {
            space: Recipient {
                number: space.space.number,
                id: space.space.id.clone(),
                name: space.space.name.clone(),
            },
            worktree: space.space.worktree.is_some(),
            wakes: false,
        },
    }
}

pub fn recipient(space: &Space) -> Recipient {
    Recipient {
        number: space.number,
        id: space.id.clone(),
        name: space.name.clone(),
    }
}

fn refusal(space: ReachedSpace, error: String) -> RefusedSpace {
    crate::log!("alert to a set refused by {}: {error}", space.space.id);
    let ReachedSpace {
        space, worktree, ..
    } = space;
    RefusedSpace {
        space,
        worktree,
        error,
    }
}

/// When `send` refuses the message, the copies made for it go.
pub async fn send_with_files<T, Send, Sending>(
    daemon: &dyn Daemon,
    space: &Space,
    source: FileSource,
    message: &str,
    files: Vec<NewFile>,
    caller: &Caller,
    send: Send,
) -> Result<T>
where
    Send: FnOnce(Vec<SentFile>) -> Sending,
    Sending: Future<Output = Result<T>>,
{
    if files.is_empty() {
        return send(Vec::new()).await;
    }
    let attaching = (daemon
        .files()
        .attach_files(space, source, message, files, caller))
    .await?;
    let sent = send(attaching.files).await;
    if sent.is_err() {
        attaching.unsent.forget().await;
    }
    sent
}
