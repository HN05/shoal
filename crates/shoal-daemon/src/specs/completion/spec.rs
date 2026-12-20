//! The parts of `specs/spaces.qnt`'s state that a replay of
//! `specs/completion.qnt` reads back from the daemon. A Quint sum type is a
//! `tag` with a `value`; the replay compares only the tags of presence and
//! agent stages.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const SPACES: [&str; 4] = ["lead", "work", "sub", "solo"];
/// The spaces the replay maps onto spaces of the daemon.
pub const COMPLETING: [&str; 2] = ["lead", "work"];
const MACHINE: &str = "m1";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Trace")]
pub struct Spec {
    /// The presence of each space of the model on the one machine.
    pub presence: BTreeMap<String, String>,
    /// Each space of [`COMPLETING`].
    pub spaces: BTreeMap<String, Observed>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Observed {
    pub agent: String,
    /// Whether the completion asked for cleanup; none while the work is open.
    pub done: Option<bool>,
    pub blocked: bool,
    pub held: bool,
    pub waiting_thread: bool,
    pub closed_by_done: bool,
}

#[derive(Deserialize)]
struct Trace {
    st: State,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    presence: BTreeMap<String, BTreeMap<String, Tagged>>,
    agent: BTreeMap<String, Tagged>,
    work: BTreeMap<String, Work>,
    blocked: BTreeMap<String, bool>,
    held: BTreeMap<String, bool>,
    waiting_thread: BTreeMap<String, bool>,
    closed_by_done: BTreeMap<String, bool>,
}

#[derive(Deserialize)]
struct Tagged {
    tag: String,
}

#[derive(Deserialize)]
#[serde(tag = "tag", content = "value")]
enum Work {
    Open,
    Done(bool),
}

impl From<Trace> for Spec {
    fn from(Trace { st }: Trace) -> Self {
        let presence = (st.presence.get(MACHINE).into_iter().flatten())
            .map(|(space, presence)| (space.clone(), presence.tag.clone()))
            .collect();
        let flag = |flags: &BTreeMap<String, bool>, space| flags.get(space).copied() == Some(true);
        let spaces = (COMPLETING.into_iter())
            .map(|space| {
                let observed = Observed {
                    agent: (st.agent.get(space)).map_or_else(String::new, |a| a.tag.clone()),
                    done: match st.work.get(space) {
                        Some(Work::Done(cleanup)) => Some(*cleanup),
                        Some(Work::Open) | None => None,
                    },
                    blocked: flag(&st.blocked, space),
                    held: flag(&st.held, space),
                    waiting_thread: flag(&st.waiting_thread, space),
                    closed_by_done: flag(&st.closed_by_done, space),
                };
                (space.to_owned(), observed)
            })
            .collect();
        Self { presence, spaces }
    }
}
