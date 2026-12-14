use std::{collections::BTreeMap, time::Duration};

use anyhow::Result;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::usage::{Account, Tokens};
use shoal_store::{
    Key, State, Write,
    log::{self, Entry, EntryClass, Query, Sequence},
};
use shoal_time::UnixTime;

use crate::{
    entries::Made,
    record::{Tool, Usage},
};

shoal_store::stored_record! {
    /// What this machine's usage records of one hour and group used.
    pub(crate) SummaryKind(Summary) kind usage_summaries {
        fn key(summary: &Summary) -> Key {
            summary.group.key()
        }
    }
    schema = crate::migrations::SCHEMA;
    writer = SummaryWriter;
    samples = tests::summaries();
}

shoal_store::stored_record! {
    /// The last usage record the summaries count.
    pub(crate) CountedKind(Counted) kind usage_summarized {
        fn key(_counted: &Counted) -> Key {
            counted_key()
        }
    }
    schema = crate::migrations::SCHEMA;
    writer = CountedWriter;
    samples = vec![Counted {
        through: Sequence::new(48_211),
    }];
}

/// The usage records a summary counts: those of one hour that share a
/// repository, mode, tool, model and account.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Group {
    /// The start of the hour, which starts on a whole hour of UTC.
    pub hour: UnixTime,
    /// The origin of the repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub mode: String,
    pub tool: Tool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Summary {
    pub group: Group,
    pub responses: u64,
    pub tokens: Tokens,
}

/// The summaries count every usage record up to `through`, and none after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Counted {
    pub through: Sequence,
}

/// Whether the summaries count every usage record the log holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Caught {
    Up,
    Behind,
}

const HOUR: Duration = Duration::from_secs(3_600);

/// The most usage records a write counts in one read of the log.
const PAGE: u32 = 1_000;

impl Group {
    fn of(made: &Made) -> Self {
        let usage = &made.usage;
        Self {
            hour: hour_of(made.at),
            origin: usage.origin.clone(),
            mode: usage.mode.clone(),
            tool: usage.tool.clone(),
            model: usage.model.clone(),
            account: usage.account.clone(),
        }
    }

    /// The group as JSON, so that an absent value never matches an empty
    /// one.
    fn key(&self) -> Key {
        Key::new(serde_json::to_string(self).expect("a group serializes"))
    }
}

impl Summary {
    fn empty(group: Group) -> Self {
        Self {
            group,
            responses: 0,
            tokens: Tokens::default(),
        }
    }

    fn plus(self, usage: &Usage) -> Self {
        Self {
            responses: self.responses.saturating_add(1),
            tokens: self.tokens.plus(usage.tokens),
            ..self
        }
    }
}

/// The start of the hour of UTC that `at` falls in.
fn hour_of(at: UnixTime) -> UnixTime {
    let hour = HOUR.as_secs().cast_signed();
    UnixTime::from_seconds(at.seconds().div_euclid(hour) * hour)
}

/// The summaries `made` changes, from those `kept` gives for each group,
/// with `made` counted.
pub(crate) fn counted(kept: impl Fn(&Group) -> Option<Summary>, made: &[Made]) -> Vec<Summary> {
    let mut changed: BTreeMap<Group, Summary> = BTreeMap::new();
    for made in made {
        let group = Group::of(made);
        let summary = (changed.remove(&group))
            .or_else(|| kept(&group))
            .unwrap_or_else(|| Summary::empty(group.clone()));
        changed.insert(group, summary.plus(&made.usage));
    }
    changed.into_values().collect()
}

/// Count every usage record the summaries do not count yet.
pub(crate) fn catch_up(tx: &Write<'_>) -> Result<()> {
    while catch_up_page(tx)? == Caught::Behind {}
    Ok(())
}

/// Count at most a page of the usage records the summaries do not count
/// yet. Without a record of what they count, they count none: the
/// summaries the store holds go, and they count the log from its start.
pub(crate) fn catch_up_page(tx: &Write<'_>) -> Result<Caught> {
    let after = match through(&tx.state()) {
        Some(through) => through,
        None => {
            forget(tx);
            Sequence::START
        }
    };
    let page = usage_after(tx, after)?;
    let state = tx.state();
    let kept = |group: &Group| state.get::<SummaryKind>(&group.key()).cloned();
    for summary in counted(kept, &page.made) {
        tx.put(&SummaryWriter::new(), summary);
    }
    let through = page.last.unwrap_or(after);
    tx.put(&CountedWriter::new(), Counted { through });
    Ok(page.caught)
}

/// The last usage record the summaries count, unless they count none.
fn through(state: &State) -> Option<Sequence> {
    (state.get::<CountedKind>(&counted_key())).map(|counted| counted.through)
}

fn forget(tx: &Write<'_>) {
    let state = tx.state();
    for summary in state.all::<SummaryKind>() {
        tx.remove(&SummaryWriter::new(), &summary.group.key());
    }
}

/// A page of the log's usage records.
struct Page {
    made: Vec<Made>,
    /// The sequence number of its last entry.
    last: Option<Sequence>,
    /// Whether the log holds no usage record past it.
    caught: Caught,
}

fn usage_after(db: &Connection, after: Sequence) -> Result<Page> {
    let query = Query {
        class: Some(EntryClass::Usage),
        ..Query::after(after, PAGE)
    };
    let entries = log::entries(db, &query)?;
    let last = entries.last().map(|entry| entry.header.sequence);
    let caught = match entries.len() < PAGE as usize {
        true => Caught::Up,
        false => Caught::Behind,
    };
    let made = (entries.into_iter())
        .filter_map(made)
        .collect::<Result<_>>()?;
    Ok(Page { made, last, caught })
}

fn made(entry: Entry) -> Option<Result<Made>> {
    let at = entry.header.at;
    let body = entry.body?;
    Some(body.decode::<Usage>().map(|usage| Made { at, usage }))
}

fn counted_key() -> Key {
    Key::new("summaries")
}

#[cfg(test)]
mod tests;
