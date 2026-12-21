//! Alerts an agent sends from its chat with `shoal send --in-chat`, through
//! the operation that sends every alert. Such an alert to the user is read
//! once the user prompts the agent in that chat.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::executions::ExecutionKind;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::{
    alerts::{Recipient, Sent},
    chat_marks::{ChatMarked, MarkedRecipients},
    files::NewFile,
    hub::routing::Queued,
    model::Located,
    protocol::AlertTarget,
    space_names::SpaceSelector,
};

use super::Mark;
use crate::{
    model::Space,
    {
        alerts::{Outgoing, Recipients, recipient},
        notifications::Source,
        scope::{Caller, ScopedExecution},
    },
};

/// Whom a marked alert goes to: each space by its ID, whom the mark shows,
/// and a machine one of them is on when that is another one.
struct Marked {
    to: AlertTarget,
    recipients: MarkedRecipients,
    elsewhere: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct MarkedAlert {
    /// A space, or each of a set's members, by its ID.
    pub(super) to: AlertTarget,
    /// By absolute path. Shoal copies them once the turn ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) attachments: Vec<NewFile>,
    /// Whom it reaches, as the mark showed them.
    pub(super) recipients: MarkedRecipients,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) wake: bool,
}

/// One line up to the coordinator or the user, lines down to agents, each
/// kept to the length and characters of such alerts, so it can always be
/// sent.
fn alert_text(to: &AlertTarget, message: Option<&str>) -> String {
    let text: String = (message.unwrap_or_default().chars())
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let (text, max) = match to {
        AlertTarget::Up => (
            text.split_whitespace().collect::<Vec<_>>().join(" "),
            crate::validate::MAX_MESSAGE_LEN,
        ),
        AlertTarget::Space { .. } | AlertTarget::Spaces { .. } => (
            shoal_text::blank_lines_trimmed(&text).to_owned(),
            crate::validate::MAX_AGENT_MESSAGE_LEN,
        ),
    };
    match text.as_str() {
        "" => super::WROTE_IN_CHAT.to_owned(),
        _ => shoal_text::cut_bytes(text, max),
    }
}

/// The text of the alert the final message `message` of `caller`'s turn
/// makes for `to`, and where it was written. One line up has its
/// references written out before its lines are joined, since joining them
/// can change what Markdown reads as code.
async fn marked_text(
    daemon: &dyn Daemon,
    caller: &Caller,
    to: &AlertTarget,
    message: Option<&str>,
) -> Result<(String, WrittenIn)> {
    let AlertTarget::Up = to else {
        return Ok((alert_text(to, message), WrittenIn::HERE));
    };
    let rendered = daemon.coordination().rendered_whole(
        daemon.coordination_daemon(),
        caller,
        &WrittenIn::HERE,
        message.unwrap_or_default(),
    );
    Ok((alert_text(to, Some(&rendered.await?)), WrittenIn::PlainText))
}

impl Spaces {
    /// Copies the attachments once the turn ends.
    pub async fn mark_chat_alert(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: AlertTarget,
        attachments: Vec<NewFile>,
        wake: bool,
    ) -> Result<ChatMarked> {
        // Space 0, the root, has no chat.
        let own = (caller.space_id.clone().unless_root())
            .context("only an agent Shoal runs writes in its chat")?;
        let space = self.space(&SpaceSelector::id(&own)).await?;
        let turn = self.marked_turn(daemon, caller, &space).await?;
        crate::workspace_files::check_sent(&attachments)?;
        let marked = self.marked_recipients(daemon, &space, to).await?;
        refuse_files_elsewhere(daemon, marked.elsewhere.as_deref(), &attachments)?;
        let alert = MarkedAlert {
            to: marked.to,
            attachments,
            recipients: marked.recipients,
            wake,
        };
        self.mark_turn(turn, Mark::Alert(alert)).await
    }

    async fn marked_recipients(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        to: AlertTarget,
    ) -> Result<Marked> {
        Ok(match to {
            AlertTarget::Up => Marked {
                to: AlertTarget::Up,
                recipients: self.recipient_up(daemon, space).await?,
                elsewhere: None,
            },
            AlertTarget::Space { space } => {
                let (space, machine) = self.located_recipient(daemon, &space).await?;
                Marked {
                    to: AlertTarget::Space {
                        space: SpaceSelector::id(&space.id),
                    },
                    elsewhere: machine.clone(),
                    recipients: MarkedRecipients::Space { space, machine },
                }
            }
            AlertTarget::Spaces { spaces } => {
                let (mut members, mut elsewhere) = (Vec::new(), None);
                for space in &spaces {
                    let (space, machine) = self.located_recipient(daemon, space).await?;
                    elsewhere = elsewhere.or(machine);
                    members.push(space);
                }
                let ids = members.iter().map(|space| SpaceSelector::id(&space.id));
                Marked {
                    to: AlertTarget::Spaces {
                        spaces: ids.collect(),
                    },
                    recipients: MarkedRecipients::Spaces { spaces: members },
                    elsewhere,
                }
            }
        })
    }

    /// Adds the name of its machine when that is another one.
    async fn located_recipient(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<(Recipient, Option<String>)> {
        Ok(match self.space_anywhere(daemon, selector).await? {
            Located::Here(space) => (recipient(&space), None),
            Located::Elsewhere { space, machine } => {
                let space = Recipient {
                    number: space.space.number,
                    id: space.space.id,
                    name: space.space.name,
                };
                (space, Some(machine.name))
            }
        })
    }

    async fn recipient_up(&self, daemon: &dyn Daemon, space: &Space) -> Result<MarkedRecipients> {
        let route =
            daemon
                .coordination()
                .route_up(daemon.coordination_daemon(), &space.id, Source::Agent);
        Ok(match route.await? {
            Recipients::Coordinator(party) => match party.unless_root() {
                Some(id) => MarkedRecipients::Coordinator {
                    space: recipient(&self.space(&SpaceSelector::id(&id)).await?),
                },
                None => MarkedRecipients::User,
            },
            Recipients::Above(_) => MarkedRecipients::CoordinatorOnAnotherMachine,
            Recipients::Spaces(_) => bail!("an alert sent up reaches one recipient"),
        })
    }

    /// Sends from the agent, under its scope at that time.
    pub(super) async fn send_marked_alert(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        turn: ExecutionId,
        alert: MarkedAlert,
        message: Option<String>,
    ) -> Result<()> {
        let caller = agent_caller(space.id.clone(), turn);
        let MarkedAlert {
            mut to,
            attachments,
            recipients,
            wake,
        } = alert;
        daemon
            .coordination()
            .scope_alert_target(daemon.coordination_daemon(), &caller, &mut to)
            .await?;
        let (message, written_in) = marked_text(daemon, &caller, &to, message.as_deref()).await?;
        let outgoing = Outgoing {
            message,
            written_in,
            attachments,
            wake,
        };
        let sent = held_as_sent(
            daemon
                .coordination()
                .send_alert(daemon.coordination_daemon(), &caller, to, outgoing)
                .await,
        )?;
        let here = recorded_here(&recipients, sent);
        self.store
            .write(move |tx| {
                shoal_daemon_base::alerts::mark_in_chat(tx, &here);
                Ok(())
            })
            .await
    }
}

/// Another machine cannot read this machine's files.
fn refuse_files_elsewhere(
    daemon: &dyn Daemon,
    elsewhere: Option<&str>,
    attachments: &[NewFile],
) -> Result<()> {
    match elsewhere {
        Some(machine) if !attachments.is_empty() => Err(daemon
            .relay()
            .files_stay_here(&format!("machine {machine}"))),
        _ => Ok(()),
    }
}

/// None while the hub holds the alert until the recipient's machine
/// connects.
fn held_as_sent(sent: Result<Sent>) -> Result<Option<Sent>> {
    match sent {
        Err(error) if error.is::<Queued>() => Ok(None),
        sent => sent.map(Some),
    }
}

/// None for another machine's space, whose IDs name that machine's alerts.
fn recorded_here(recipients: &MarkedRecipients, sent: Option<Sent>) -> Vec<i64> {
    match (recipients, sent) {
        (
            MarkedRecipients::Space {
                machine: Some(_), ..
            },
            _,
        )
        | (_, None) => Vec::new(),
        (_, Some(sent)) => sent.alerts,
    }
}

/// The caller the marked turn sends as.
pub(super) fn agent_caller(space_id: SpaceId, turn: ExecutionId) -> Caller {
    Caller {
        execution: Some(ScopedExecution {
            id: turn,
            kind: ExecutionKind::Command,
            agent_execution: None,
        }),
        ..Caller::of_space(space_id)
    }
}

#[cfg(test)]
mod tests;
