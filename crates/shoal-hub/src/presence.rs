//! The hub's record of when each machine was there. A mark shortly after a
//! span's end extends it, so a network blip or a daemon restart never
//! shows as a gap.
use std::time::Duration;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use shoal_protocol::time::UnixTime;

use crate::members::record;
use crate::members::record::HubMemberKind;

shoal_store::stored_record! {
    /// A time a machine was there, from its start to its end.
    pub(crate) SpanKind(StoredSpan) kind hub_presence {
        const REFERENCES: &'static [Reference<StoredSpan>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |span| Some(Key::new(span.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredSpan>] = &[BY_MEMBER];

        fn key(span: &StoredSpan) -> Key {
            span_key(&span.member_id, span.started_at)
        }
    }
    schema = crate::SCHEMA;
    writer = SpanWriter;
    samples = vec![StoredSpan {
        member_id: MemberId::from("laptop".to_owned()),
        started_at: UnixTime::from_seconds(1_700_000_000),
        ended_at: UnixTime::from_seconds(1_700_000_600),
    }];
}

/// The spans of each machine.
const BY_MEMBER: Index<StoredSpan> = Index {
    name: "by_member",
    key: |span| Some(Key::new(span.member_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSpan {
    member_id: MemberId,
    started_at: UnixTime,
    ended_at: UnixTime,
}

/// The key of `member`'s span that started at `started_at`.
fn span_key(member: &MemberId, started_at: UnixTime) -> Key {
    Key::of(&[member.as_str(), &started_at.to_string()])
}

/// How long the hub keeps a span after it ended.
pub const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The shortest absence that ends a span.
pub const SHORT_GAP: Duration = Duration::from_secs(5 * 60);

/// A time `member` was there, from `start` to `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: UnixTime,
    pub end: UnixTime,
}

/// When the hub has seen `member` there: since when, none before it was,
/// and its spans of the last [`KEPT`], oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    pub since: Option<UnixTime>,
    pub spans: Vec<Span>,
}

/// Record that `member` is there at `now`: its latest span lasts until
/// `now` when it ended less than [`SHORT_GAP`] before, and a new one
/// starts otherwise.
pub fn mark(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<()> {
    extend_span(tx, member, now)?;
    record::update(tx, member, |stored| {
        stored.present_since.get_or_insert(now);
    })?;
    Ok(())
}

/// Extend `member`'s last span to `now` when it ended a short gap ago, or
/// else start a new one.
fn extend_span(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<()> {
    let state = tx.state();
    let latest = stored_spans(&state, member).into_iter().last();
    let span = match latest {
        Some(latest) if latest.ended_at > now - SHORT_GAP => StoredSpan {
            ended_at: latest.ended_at.max(now),
            ..latest
        },
        _ => StoredSpan {
            member_id: member.clone(),
            started_at: now,
            ended_at: now,
        },
    };
    tx.put(&SpanWriter::new(), span);
    Ok(())
}

pub fn prune(tx: &Write<'_>, now: UnixTime) -> Result<()> {
    let state = tx.state();
    for span in state
        .all::<SpanKind>()
        .filter(|span| span.ended_at < now - KEPT)
    {
        tx.remove(
            &SpanWriter::new(),
            &span_key(&span.member_id, span.started_at),
        );
    }
    Ok(())
}

/// When the hub has seen `member` there, with its spans that end within
/// [`KEPT`] of `now`.
pub fn history(state: &State, member: &MemberId, now: UnixTime) -> History {
    History {
        since: record::stored(state, member).and_then(|stored| stored.present_since),
        spans: spans(state, member, now - KEPT),
    }
}

/// `member`'s spans, earliest first.
fn stored_spans(state: &State, member: &MemberId) -> Vec<StoredSpan> {
    let mut spans: Vec<StoredSpan> = (state
        .find::<SpanKind>(&BY_MEMBER, &Key::new(member.as_str())))
    .cloned()
    .collect();
    spans.sort_by_key(|span| span.started_at);
    spans
}

/// `member`'s spans that end at `from` or later, earliest first.
fn spans(state: &State, member: &MemberId, from: UnixTime) -> Vec<Span> {
    (stored_spans(state, member).into_iter())
        .filter(|span| span.ended_at >= from)
        .map(|span| Span {
            start: span.started_at,
            end: span.ended_at,
        })
        .collect()
}

#[cfg(test)]
mod tests;
