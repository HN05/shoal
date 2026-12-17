//! Sending alerts and withdrawing unread ones.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::callers::reach::Need;
use shoal_store::Write;

use super::{About, Alert, NewAlert, Reader, Recipients, Route, Sender, Sent};
use crate::{
    model::Space,
    repository::Selector,
    scope::{Caller, Requester},
};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::files::{FileSource, NewFile, SentFile};
use shoal_protocol::references::{Mention, WrittenIn};
use shoal_protocol::{
    alerts::{AlertKind, Reached, ReachedSpace, Recipient, RefusedSpace, ShownAlert},
    hub::Member,
    model::Located,
    protocol::{AlertMethod, AlertTarget, Operation},
    space_names::SpaceSelector,
};

/// What an alert says: its message, and the entities the message
/// references.
#[derive(Clone)]
struct Said {
    message: String,
    mentions: Vec<Mention>,
}

impl Said {
    /// The message with each reference in plain text by whole selectors,
    /// for a machine that cannot resolve them where they were written.
    fn whole_text(&self) -> String {
        shoal_protocol::references::rendered_mentions(&self.message, &self.mentions)
    }
}

/// An alert to another machine's space `space`, which `machine` runs.
struct AlertElsewhere<'a> {
    space: &'a SpaceId,
    machine: &'a Member,
    message: String,
    attachments: Vec<NewFile>,
}

impl Coordination {
    /// What `message` from `caller`, written where `written_in` says, says,
    /// with the entities it references.
    async fn said(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        written_in: &WrittenIn,
        message: String,
    ) -> Result<Said> {
        let mentions = self.mentions(daemon, caller, written_in, &message).await?;
        Ok(Said { message, mentions })
    }

    /// Send `message` with `attachments` from `caller`, or from the user
    /// without one, to `to`, its references resolving where `written_in`
    /// says; where it went.
    pub async fn send_alert(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: AlertTarget,
        message: String,
        attachments: Vec<NewFile>,
        written_in: &WrittenIn,
    ) -> Result<Sent> {
        match to {
            AlertTarget::Up => {
                ensure!(
                    caller.has_space_above(),
                    "the user has no space above; name a space to send to"
                );
                (self.send_up(daemon, caller, message, attachments, written_in)).await
            }
            AlertTarget::Space { space } => {
                let said = self.said(daemon, caller, written_in, message).await?;
                (self.send_space_said(daemon, caller, &space, said, attachments)).await
            }
            AlertTarget::All { repository } => {
                let said = self.said(daemon, caller, written_in, message).await?;
                let route = Route::All {
                    caller,
                    repository: repository.as_ref(),
                };
                self.send_down(daemon, caller, route, said, attachments, false)
                    .await
            }
        }
    }

    /// Send `message` from `caller`'s space up to its coordinator, or else
    /// the user, with copies of the files `attachments`, which the space's
    /// attached files keep for as long as its results; it may be empty
    /// when the files are the message, its references resolving where
    /// `written_in` says. A message to the user is one line, since it may
    /// show as a terminal notification.
    async fn send_up(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        message: String,
        attachments: Vec<NewFile>,
        written_in: &WrittenIn,
    ) -> Result<Sent> {
        if !message.is_empty() || attachments.is_empty() {
            crate::validate::message(&message)?;
        }
        shoal_protocol::files::check_sent(&attachments)?;
        let mentions = self.mentions(daemon, caller, written_in, &message).await?;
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
                    ..sent_alert(about, message, &files)
                };
                self.record_sent(daemon, alert).await
            },
        ))
        .await?;
        crate::events::record_alert(&self.store, &id, text, sent.alerts.clone()).await;
        Ok(sent)
    }

    /// Send `message` from `caller` to the agent of the space `selector`
    /// names, which receives it now, once its agent next runs, or once one
    /// starts there.
    pub async fn send_space_message(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        message: String,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        let said = self.said(daemon, caller, &WrittenIn::HERE, message).await?;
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
            };
            return self.send_elsewhere(daemon, caller, alert).await;
        }
        let route = Route::Space(selector);
        self.send_down(daemon, caller, route, said, attachments, true)
            .await
    }

    /// Send `alert` from `caller` to its space, which another machine runs,
    /// as a request to send it there would: through the hub, which holds it
    /// while that machine is offline, when it reached no one yet.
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
            written_in: WrittenIn::Elsewhere,
            message: alert.message,
            attachments: alert.attachments,
        });
        let answer = daemon
            .relay()
            .ask_machine_or_hold(alert.machine, operation, caller);
        Sent::try_from(answer.await?)
    }

    /// Send `message` from `caller` to every workspace and chat with an
    /// agent, running, reattaching, stopped, queued or waiting for its
    /// restore, that its scope reaches but its own space, of `repository`
    /// when it names one. An agent that does not run reads the message
    /// once it next runs, which the message does not cause, except for a
    /// restore waiting for an update. A space that refuses the message,
    /// such as one whose unread alerts are full or that removal took
    /// meanwhile, is listed with why, and the others still receive it.
    /// Identical unread alerts collapse, so sending again does not repeat it
    /// to recipients that have not read it yet.
    pub async fn send_all_message(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        repository: Option<&Selector>,
        message: String,
        attachments: Vec<NewFile>,
    ) -> Result<Sent> {
        let said = self.said(daemon, caller, &WrittenIn::HERE, message).await?;
        let route = Route::All { caller, repository };
        self.send_down(daemon, caller, route, said, attachments, false)
            .await
    }

    /// Send `message` from `caller` to each space `route` reaches, which
    /// the log of the caller's space records; a refusal fails the whole
    /// send when `refusals_fail`, and otherwise lists the space that
    /// refused it.
    async fn send_down(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        route: Route<'_>,
        said: Said,
        attachments: Vec<NewFile>,
        refusals_fail: bool,
    ) -> Result<Sent> {
        let Recipients::Spaces(spaces) = self.route(daemon, route).await? else {
            bail!("an alert sent down reaches spaces");
        };
        let sender = self.sender(daemon, caller).await?;
        let mut sent = Sent::default();
        for (space, reader) in spaces {
            let (text, files) = (said.clone(), attachments.clone());
            let queued = match self
                .send_to(daemon, space.clone(), &sender, text, files, caller)
                .await
            {
                Err(error) if refusals_fail => return Err(error),
                queued => queued,
            };
            if let Ok(id) = queued {
                sent.alerts.push(id);
            }
            outcome(&mut sent.reached, reader, queued.map(drop)).space(&space);
        }
        if let Some(id) = caller.space_id.clone().unless_root()
            && !sent.alerts.is_empty()
        {
            let alerts = sent.alerts.clone();
            crate::events::record_alert(&self.store, &id, said.message, alerts).await;
        }
        Ok(sent)
    }

    /// Queue what `said` says from `sender` for the agent of `space`, with
    /// copies of the files `attachments`, attached by `caller`; without
    /// text, the files are the message. An identical unread alert is not
    /// repeated. Returns the alert's ID.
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

    /// Narrow `to`, where the scoped `caller` sends an alert, to what its
    /// scope reaches: a space below its own, here or on another machine,
    /// by its ID, or the agents below it of its own repository.
    pub async fn scope_alert_target(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: &mut AlertTarget,
    ) -> Result<()> {
        const REFUSAL: &str = "scoped processes send alerts down only to the spaces below theirs";
        match to {
            AlertTarget::Space { space } => {
                let id = (self.reached_space(daemon, caller, space, Need::Below)).await?;
                *space = SpaceSelector::id(&id);
            }
            AlertTarget::All {
                repository: Some(repository),
            } => {
                *repository = self
                    .own_repository(daemon, caller, repository, REFUSAL)
                    .await?;
            }
            AlertTarget::Up | AlertTarget::All { repository: None } => {}
        }
        Ok(())
    }

    /// Who an alert from `caller` comes from: its space, which it names,
    /// else the user. A caller another machine vouches for names its space
    /// by its ID alone, since this machine does not keep that space.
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

    /// Delete the unread alert `id` that `caller`, the root at space 0,
    /// sent: the one a list `shown` it as when it names one, else the one
    /// to the space `recipient` names when it names one. A read alert
    /// stays; a correction follows it.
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

    /// Delete the unread alert `id` that `caller` sent where a list showed
    /// it as `shown`: on the machine that keeps it, and for a space's alert
    /// only while that space is there.
    async fn withdraw_shown(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: i64,
        shown: ShownAlert,
    ) -> Result<Alert> {
        if let Some(machine) = shown.machine.clone() {
            // The alert is that machine's own there.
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

    /// Delete the unread alert `id` that `caller` sent, to the space
    /// `recipient` names when it names one. A recipient another machine
    /// has refuses it here, which sends the request on to that machine,
    /// where the alert is.
    async fn withdraw_numbered(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        recipient: Option<&SpaceSelector>,
        id: i64,
    ) -> Result<Alert> {
        let recipient = match recipient {
            Some(recipient) => Some(daemon.spaces().space(recipient).await?.id),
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

/// Withdraw the alert `id` that the machine `machine` keeps, the one a
/// list `shown` it as there when it names one, as `caller`, on that
/// machine.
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

/// The message `message` the space `about` sends with Shoal's copies
/// `files`.
pub fn sent_alert(about: About, message: String, files: &[SentFile]) -> NewAlert {
    let alert = NewAlert {
        sender: Sender::Space,
        ..NewAlert::shoal(AlertKind::Message, about, message)
    };
    alert.with_files(files)
}

impl Coordination {
    /// Withdraw the alert `id` to the user, which `caller` sent, on the
    /// other machine that keeps it, as a sender that moved here since
    /// does; none when this machine keeps it unread or knows no other that
    /// keeps it.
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

/// The alert `id` that the space `sender` sent, or the user without one,
/// to the space `recipient` when there is one; the one at the place `seq`
/// when it names one.
struct Withdrawn {
    id: i64,
    seq: Option<i64>,
    sender: Option<SpaceId>,
    recipient: Option<SpaceId>,
}

impl Withdrawn {
    /// Delete the alert while it is unread.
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

/// Where a space goes in `reached` once an alert to it was `sent`: among
/// those that refused it, or else by its `reader`.
fn outcome(reached: &mut Reached, reader: Reader, sent: Result<()>) -> Outcome<'_> {
    match (sent, reader) {
        (Err(error), _) => Outcome::Refused(&mut reached.refused, format!("{error:#}")),
        (Ok(()), Reader::Now) => Outcome::Reached(&mut reached.now),
        (Ok(()), Reader::OnStart) => Outcome::Reached(&mut reached.on_start),
        (Ok(()), Reader::Nobody) => Outcome::Reached(&mut reached.without_agent),
    }
}

/// The list of a [`Reached`] that a space joins.
enum Outcome<'a> {
    Reached(&'a mut Vec<ReachedSpace>),
    Refused(&'a mut Vec<RefusedSpace>, String),
}

impl Outcome<'_> {
    /// Add `space` to the list, with whether it has a worktree.
    fn space(self, space: &Space) {
        let reached = ReachedSpace {
            space: recipient(space),
            worktree: space.worktree().is_some(),
        };
        match self {
            Self::Reached(spaces) => spaces.push(reached),
            Self::Refused(refused, error) => refused.push(refusal(reached, error)),
        }
    }
}

/// `space` as an alert's result names it.
pub fn recipient(space: &Space) -> Recipient {
    Recipient {
        number: space.number,
        id: space.id.clone(),
        name: space.name.clone(),
    }
}

/// `space` refusing an alert for `error`, which the daemon logs.
fn refusal(space: ReachedSpace, error: String) -> RefusedSpace {
    crate::log!(
        "alert to every agent refused by {}: {error}",
        space.space.id
    );
    RefusedSpace { space, error }
}

/// Hand `message`, such as an alert or a post, from `space` to `send`,
/// passing it copies of the files `files` recorded as coming from `source`
/// and attached by `caller`. When `send` refuses the message, the copies
/// made for it go.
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
