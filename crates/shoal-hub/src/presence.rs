//! A mark shortly after a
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

fn span_key(member: &MemberId, started_at: UnixTime) -> Key {
    Key::of(&[member.as_str(), &started_at.to_string()])
}

pub const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub const SHORT_GAP: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: UnixTime,
    pub end: UnixTime,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    pub since: Option<UnixTime>,
    pub spans: Vec<Span>,
}

pub fn mark(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<()> {
    extend_span(tx, member, now)?;
    record::update(tx, member, |stored| {
        stored.last_seen = Some(now);
        stored.present_since.get_or_insert(now);
    })?;
    Ok(())
}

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

pub fn history(state: &State, member: &MemberId, now: UnixTime) -> History {
    History {
        since: record::stored(state, member).and_then(|stored| stored.present_since),
        spans: spans(state, member, now - KEPT),
    }
}

fn stored_spans(state: &State, member: &MemberId) -> Vec<StoredSpan> {
    let mut spans: Vec<StoredSpan> = (state
        .find::<SpanKind>(&BY_MEMBER, &Key::new(member.as_str())))
    .cloned()
    .collect();
    spans.sort_by_key(|span| span.started_at);
    spans
}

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
