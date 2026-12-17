use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reviews::Severity;
use shoal_protocol::surfaces::Surface;
use shoal_protocol::threads::{
    Disputed, NewPost, Outcome, Resolution, Sender, Settling, Side, Thread,
};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{State, Write};

use super::posting::{self, Attached, Poster};
use super::records;
use super::stored::ThreadStateKind;
use crate::scope::Caller;
use crate::{
    Coordination,
    daemon::{Daemon, Records},
    ids,
};
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    pub(crate) SettlingKind(StoredSettling) kind finding_settlements {
        const REFERENCES: &'static [Reference<StoredSettling>] = &[Reference::kind::<ThreadStateKind>(
            "thread",
            |settling| Some(ids::key(settling.thread_id)),
            OnRemove::Cascade,
        )];

        fn key(settling: &StoredSettling) -> shoal_store::Key {
            ids::key(settling.thread_id)
        }

        fn affects(state: &State, settling: &StoredSettling) -> Vec<Affected> {
            crate::threads::affected_by_thread(state, settling.thread_id)
        }
    }
    schema = crate::SCHEMA;
    writer = SettlingWriter;
    samples = tests::settlings();
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSettling {
    thread_id: i64,
    post_id: i64,
    outcome: StoredDisputed,
    proposer: SpaceId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub(crate) enum StoredDisputed {
    FalsePositive {
        reason: String,
    },
    WontFix {
        reason: String,
    },
    Deferred {
        issue: String,
    },
    Withdrawn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

impl From<Disputed> for StoredDisputed {
    fn from(disputed: Disputed) -> Self {
        match disputed {
            Disputed::FalsePositive { reason } => Self::FalsePositive { reason },
            Disputed::WontFix { reason } => Self::WontFix { reason },
            Disputed::Deferred { issue } => Self::Deferred { issue },
            Disputed::Withdrawn { reason } => Self::Withdrawn { reason },
        }
    }
}

impl From<StoredDisputed> for Disputed {
    fn from(stored: StoredDisputed) -> Self {
        match stored {
            StoredDisputed::FalsePositive { reason } => Self::FalsePositive { reason },
            StoredDisputed::WontFix { reason } => Self::WontFix { reason },
            StoredDisputed::Deferred { issue } => Self::Deferred { issue },
            StoredDisputed::Withdrawn { reason } => Self::Withdrawn { reason },
        }
    }
}

const AGREE: &str = "agree";
const DISAGREE: &str = "disagree";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    Agree,
    Disagree,
}

impl Answer {
    pub(super) fn of(action: &str) -> Option<Self> {
        match action {
            AGREE => Some(Self::Agree),
            DISAGREE => Some(Self::Disagree),
            _ => None,
        }
    }
}

/// A `fixed` outcome needs none since the next review checks it, and a
/// `duplicate` leaves its original open.
pub(super) fn needs_agreement(
    thread: &Thread,
    side: Side,
    outcome: &Outcome,
    agrees_itself: bool,
) -> bool {
    let blocker = (thread.finding.as_ref())
        .is_some_and(|finding| finding.reviewer && finding.severity == Some(Severity::Blocker));
    let disputes = Disputed::of(outcome).is_some();
    blocker && disputes && side == Side::Holder && !agrees_itself
}

pub(super) fn answers_for_reviewer(
    agrees_for_reviewers: bool,
    thread: &Thread,
    post: &NewPost,
) -> bool {
    let (Some(settling), Some(answer)) = (&thread.settling, &post.answer) else {
        return false;
    };
    agrees_for_reviewers && answer.post.is_none_or(|answered| answered == settling.post)
}

pub(super) fn proposal(outcome: &Outcome) -> NewPost {
    let text = format!(
        "Resolve this blocker as {}? It stays open until its reviewer or the user agrees.",
        outcome.describe()
    );
    NewPost {
        text,
        ui: Some(Surface::buttons(&[
            (AGREE, "Agree"),
            (DISAGREE, "Disagree"),
        ])),
        ..NewPost::default()
    }
}

impl Coordination {
    pub(super) async fn propose_settlement(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
        outcome: &Outcome,
    ) -> Result<Thread> {
        let disputed = Disputed::of(outcome).context("only a disputing outcome waits")?;
        let poster = self
            .poster(daemon, caller, Some(Side::Holder), &thread.holder)
            .await?;
        let post = proposal(outcome);
        let proposer = caller.space_id.clone();
        let (id, outside) = (thread.id, self.records.clone());
        let (thread, follow_ups) = self
            .store
            .write(move |tx| {
                let attached = Attached::default();
                let (posted, follow_ups) =
                    posting::record_post(tx, id, &poster, &post, attached, false, &*outside)?;
                let post_id = (posted.posts.last().map(|post| post.id))
                    .context("the proposal is the thread's latest post")?;
                record(tx, id, post_id, disputed, proposer);
                Ok((records::reread(tx, id)?, follow_ups))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(thread)
    }
}

fn record(tx: &Write<'_>, thread_id: i64, post_id: i64, outcome: Disputed, proposer: SpaceId) {
    let settling = StoredSettling {
        thread_id,
        post_id,
        outcome: outcome.into(),
        proposer,
    };
    tx.put(&SettlingWriter::new(), settling);
}

pub(super) fn clear(tx: &Write<'_>, thread_id: i64) {
    if tx
        .state()
        .get::<SettlingKind>(&ids::key(thread_id))
        .is_some()
    {
        tx.remove(&SettlingWriter::new(), &ids::key(thread_id));
    }
}

pub(super) fn shown(state: &State, thread_id: i64) -> Result<Option<Settling>> {
    let Some(settling) = state.get::<SettlingKind>(&ids::key(thread_id)) else {
        return Ok(None);
    };
    Ok(Some(Settling {
        outcome: settling.outcome.clone().into(),
        post: settling.post_id,
    }))
}

/// The reviewer's agreement settles its review's finding with everything
/// it was told, which the review then records. The user's needs no record.
pub(super) fn answered(
    tx: &Write<'_>,
    thread: &Thread,
    poster: &Poster,
    post: &NewPost,
    outside: &dyn Records,
) -> Result<()> {
    let id = thread.id;
    let Some(answer) = &post.answer else {
        return Ok(());
    };
    let Some(settling) = tx.state().get::<SettlingKind>(&ids::key(id)).cloned() else {
        return Ok(());
    };
    if answer.post != Some(settling.post_id) {
        return Ok(());
    }
    match Answer::of(&answer.action) {
        Some(Answer::Agree) => agree(tx, thread, settling, poster, outside),
        Some(Answer::Disagree) => {
            clear(tx, id);
            Ok(())
        }
        None => Ok(()),
    }
}

fn agree(
    tx: &Write<'_>,
    thread: &Thread,
    settling: StoredSettling,
    poster: &Poster,
    outside: &dyn Records,
) -> Result<()> {
    let resolution = Resolution {
        outcome: Disputed::from(settling.outcome).outcome(),
        by: Sender::Space,
        by_space: Some(settling.proposer),
        resolved_at: crate::time::UnixTime::now(),
    };
    records::set_resolution(tx, thread.id, Some(&resolution))?;
    let review = thread.finding.as_ref().and_then(|finding| finding.review);
    match (poster.sender, &poster.space, review) {
        (Sender::Space, Some(space), Some(review)) => outside
            .reviews()
            .record_reviewer_agreement(tx, review, thread.id, &space.id),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
