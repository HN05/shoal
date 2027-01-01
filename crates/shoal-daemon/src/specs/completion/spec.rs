use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const SPACES: [&str; 4] = ["lead", "work", "sub", "solo"];
pub const COMPLETING: [&str; 2] = ["lead", "work"];
const MACHINE: &str = "m1";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Trace")]
pub struct Spec {
    pub presence: BTreeMap<String, String>,
    pub spaces: BTreeMap<String, Observed>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Observed {
    pub agent: String,
    pub done: Option<bool>,
    pub blocked: bool,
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
                    waiting_thread: flag(&st.waiting_thread, space),
                    closed_by_done: flag(&st.closed_by_done, space),
                };
                (space.to_owned(), observed)
            })
            .collect();
        Self { presence, spaces }
    }
}
