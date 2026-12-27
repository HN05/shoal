use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Need;

use super::{About, NewAlert, Reader, Sender, Sent};
use crate::{
    model::Space,
    scope::{Caller, Requester},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::files::{FileSource, NewFile, SentFile};
use shoal_protocol::references::{Mention, WrittenIn};
use shoal_protocol::{
    alerts::{AlertKind, Reached, ReachedSpace, Recipient, RefusedSpace},
    hub::Member,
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

pub(super) struct Said {
    message: String,
    mentions: Vec<Mention>,
    wake: bool,
}

impl Said {
    /// `message` alone, which references nothing here.
    pub(super) fn plain(message: String, wake: bool) -> Self {
        Self {
            message,
            mentions: Vec::new(),
            wake,
        }
    }

    /// The message with each reference in plain text by whole selectors,
    /// for a machine that cannot resolve them where they were written.
    pub(super) fn whole_text(&self) -> String {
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
        let sender = self.sender(daemon, caller).await?;
        let alert = alert_down(&sender, said, &attachments)?;
        let message = alert.message.clone();
        let mut sent = Sent::default();
        let number = self
            .queue_down(daemon, caller, space, alert, attachments, &mut sent.reached)
            .await?;
        sent.alerts.push(number);
        if let Some(id) = caller.space_id.clone().unless_root() {
            crate::events::record_alert(&self.store, &id, message, vec![number]).await;
        }
        Ok(sent)
    }

    /// Queue `alert` with `attachments` for the agent of `space`, which it
    /// adds to `reached`. Returns the alert's number.
    pub(super) async fn queue_down(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: Space,
        alert: NewAlert,
        attachments: Vec<NewFile>,
        reached: &mut Reached,
    ) -> Result<i64> {
        let (reader, alert) = self.read_in(daemon, &space.id, alert).await?;
        let received = ReachedSpace {
            wakes: alert.wakes,
            ..self::reached(&space)
        };
        let number = if attachments.is_empty() {
            (daemon.messages())
                .queue_alert(&space.id, alert, false)
                .await?
        } else {
            (daemon.files())
                .queue_with_files(space, alert, attachments, caller)
                .await?
        };
        read_by(reached, reader).push(received);
        Ok(number)
    }

    /// When the agent of the space `id` reads `alert`, and the alert as it
    /// wakes that agent.
    pub(super) async fn read_in(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        alert: NewAlert,
    ) -> Result<(Reader, NewAlert)> {
        let reader = Self::reader(&daemon.agents().own_agents().await?, id);
        let alert = waking_first_turn(daemon, id, reader, alert).await;
        Ok((reader, alert))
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
}

/// The alert that says what `said` does to a space's agent, from `sender`,
/// with `attachments` to follow.
pub(super) fn alert_down(
    sender: &(Sender, About),
    said: Said,
    attachments: &[NewFile],
) -> Result<NewAlert> {
    if !said.message.is_empty() || attachments.is_empty() {
        crate::validate::agent_message(&said.message)?;
    }
    Ok(NewAlert {
        sender: sender.0,
        references: said.mentions,
        wakes: said.wake,
        ..NewAlert::shoal(AlertKind::Message, sender.1.clone(), said.message)
    })
}

pub fn sent_alert(about: About, message: String, files: &[SentFile]) -> NewAlert {
    let alert = NewAlert {
        sender: Sender::Space,
        ..NewAlert::shoal(AlertKind::Message, about, message)
    };
    alert.with_files(files)
}

/// `alert` to the space `id`, whose agent `reader` names, waking an agent
/// that has taken no turn: no later activity of its own would carry the
/// alert, so it starts the agent's first turn.
async fn waking_first_turn(
    daemon: &dyn Daemon,
    id: &SpaceId,
    reader: Reader,
    alert: NewAlert,
) -> NewAlert {
    let first_turn = reader != Reader::Nobody && daemon.agents().takes_first_turn(id).await;
    let wakes = alert.wakes || first_turn;
    alert.waking(wakes)
}

/// The spaces of `reached` whose agents read an alert as `reader` does.
pub(super) fn read_by(reached: &mut Reached, reader: Reader) -> &mut Vec<ReachedSpace> {
    match reader {
        Reader::Now => &mut reached.now,
        Reader::OnStart => &mut reached.on_start,
        Reader::Nobody => &mut reached.without_agent,
    }
}

pub(super) fn reached(space: &Space) -> ReachedSpace {
    ReachedSpace {
        space: recipient(space),
        worktree: space.worktree().is_some(),
        wakes: false,
    }
}

/// A space of this machine or another, as an alert's outcome names it.
pub(super) fn reached_of(space: &Located) -> ReachedSpace {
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

pub(super) fn refusal(space: ReachedSpace, error: String) -> RefusedSpace {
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
