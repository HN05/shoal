use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::{
    chat_marks::{ChatMark, ChatMarked},
    space_names::SpaceSelector,
    threads::ThreadNumber,
};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::thread_numbers::ThreadNumberKind;
use shoal_store::{Key, RecordedExecutionKind, State, Write};

use crate::{
    follow_ups::{FollowUp, FollowUps},
    model::Space,
    scope::Caller,
};

/// Stands in for the agent's text when its hook does not pass the turn's final
/// message.
pub const WROTE_IN_CHAT: &str = "The agent wrote in its chat; attach to its session to read it.";

mod alerts;
mod unsent;

use alerts::MarkedAlert;
use unsent::unsent;

shoal_store::stored_record! {
    pub(crate) MarkKind(StoredMark) kind chat_marks {
        const REFERENCES: &'static [Reference<StoredMark>] = &[
            Reference::kind::<RecordedExecutionKind>(
                "execution",
                |marked| Some(Key::new(marked.execution_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<ThreadNumberKind>(
                "thread",
                |marked| match marked.mark {
                    Mark::Post(thread) => Some(Key::new(thread.to_string())),
                    Mark::Alert(_) => None,
                },
                OnRemove::Cascade,
            ),
        ];

        fn key(marked: &StoredMark) -> Key {
            Key::new(marked.execution_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = MarkWriter;
    samples = tests::marks();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredMark {
    execution_id: ExecutionId,
    #[serde(flatten)]
    mark: Mark,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mark {
    Post(i64),
    Alert(MarkedAlert),
}

fn put(tx: &Write<'_>, execution: &ExecutionId, mark: &Mark) -> Result<Option<ChatMark>> {
    let replaced = match take(tx, execution) {
        Some(replaced) => Some(shown(&tx.state(), &replaced)?),
        None => None,
    };
    let execution_id = execution.clone();
    let mark = mark.clone();
    tx.put(&MarkWriter::new(), StoredMark { execution_id, mark });
    Ok(replaced)
}

fn take(tx: &Write<'_>, execution: &ExecutionId) -> Option<Mark> {
    let key = Key::new(execution.as_str());
    let marked = tx.state().get::<MarkKind>(&key)?.mark.clone();
    tx.remove(&MarkWriter::new(), &key);
    Some(marked)
}

fn taken(tx: &Write<'_>, execution: &ExecutionId) -> Result<Option<(Mark, ChatMark)>> {
    let Some(mark) = take(tx, execution) else {
        return Ok(None);
    };
    let shown = shown(&tx.state(), &mark)?;
    Ok(Some((mark, shown)))
}

/// The alert mark of `execution`'s turn, which the user's prompt answered
/// and so took. The prompt is the reply a post mark waits for.
fn answered(tx: &Write<'_>, execution: &ExecutionId) -> Result<Option<ChatMark>> {
    Ok(match taken(tx, execution)? {
        Some((Mark::Alert(_), shown)) => Some(shown),
        Some((Mark::Post(_), _)) | None => None,
    })
}

fn shown(state: &State, mark: &Mark) -> Result<ChatMark> {
    Ok(match mark {
        Mark::Post(id) => ChatMark::Post {
            thread: crate::threads::number_of(state, *id)?,
        },
        Mark::Alert(alert) => ChatMark::Alert {
            to: alert.recipients.clone(),
        },
    })
}

impl Spaces {
    async fn marked_turn(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
    ) -> Result<ExecutionId> {
        let execution = caller.execution_id();
        let (execution, agent) = daemon.callers().agent_turn(space, execution).await?;
        let settings = daemon.settings().space_settings(space).await?;
        ensure!(
            settings.integration(&agent).reports_turn_ends(),
            "agent {agent} has no Shoal hook that ends its turns; give the text to shoal send instead"
        );
        Ok(execution)
    }

    async fn mark_turn(&self, turn: ExecutionId, mark: Mark) -> Result<ChatMarked> {
        self.store
            .write(move |tx| {
                let replaced = put(tx, &turn, &mark)?;
                let mark = shown(&tx.state(), &mark)?;
                Ok(ChatMarked { mark, replaced })
            })
            .await
    }

    pub async fn mark_chat_post(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        number: ThreadNumber,
    ) -> Result<ChatMarked> {
        let space = self.space(selector).await?;
        let turn = self.marked_turn(daemon, caller, &space).await?;
        let thread = daemon
            .coordination()
            .chat_post_thread(daemon.coordination_daemon(), caller, &space, number)
            .await?;
        self.mark_turn(turn, Mark::Post(thread.id)).await
    }

    /// The turn ends either way, so a failure is logged and told to the agent,
    /// which may send the message again.
    pub async fn end_marked_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<&ExecutionId>,
        final_message: Option<String>,
    ) {
        let Some(execution) = execution else {
            return;
        };
        let sent = self.send_marked(daemon, selector, execution.to_owned(), final_message);
        if let Err(error) = sent.await {
            crate::log!("final message of {selector}'s turn not sent: {error:#}");
        }
    }

    async fn send_marked(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        turn: ExecutionId,
        message: Option<String>,
    ) -> Result<()> {
        let space = self.space(selector).await?;
        let taken = {
            let turn = turn.clone();
            self.store.write(move |tx| taken(tx, &turn)).await?
        };
        let Some((mark, shown)) = taken else {
            return Ok(());
        };
        let sent = match mark {
            Mark::Post(thread) => {
                let caller = alerts::agent_caller(space.id.clone(), turn);
                let coordination = daemon.coordination();
                (coordination.post_marked(
                    daemon.coordination_daemon(),
                    &caller,
                    &space,
                    thread,
                    message,
                ))
                .await
            }
            Mark::Alert(alert) => {
                (self.send_marked_alert(daemon, &space, turn, alert, message)).await
            }
        };
        if let Err(error) = &sent {
            let why = format!("sending it failed: {error:#}");
            let told = daemon
                .messages()
                .queue_alert(&space.id, unsent(&shown, &why), false);
            if let Err(error) = told.await {
                crate::log!(
                    "{}'s agent not told of its unsent message: {error:#}",
                    space.id
                );
            }
        }
        sent
    }

    pub async fn reply_in_chat(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<&ExecutionId>,
        prompt: Option<String>,
    ) -> Result<()> {
        daemon.agents().note_interaction(selector).await;
        let space = self.space(selector).await?;
        let (turn, id) = (execution.cloned(), space.id.clone());
        let records = self.records.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                let answered = match &turn {
                    Some(turn) => answered(tx, turn)?,
                    None => None,
                };
                // Alerts are one-way, so the user's prompt is no reply to them.
                shoal_daemon_base::alerts::mark_read_in_chat(tx, &id);
                let replies = crate::threads::record_chat_replies(
                    tx,
                    records.coordination(),
                    &id,
                    prompt.as_deref(),
                )?;
                let replied = FollowUps::call(FollowUp::Coordination(replies));
                let Some(answered) = answered else {
                    return Ok(replied);
                };
                // After the alerts the prompt read, so this one stays unread.
                let alert = unsent(&answered, "the user's prompt answered your turn");
                Ok(replied.and(crate::alerting::tell_agent(tx, &*records, &id, &alert)?))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await
    }
}

#[cfg(test)]
mod tests;
