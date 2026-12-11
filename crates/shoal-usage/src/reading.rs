use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use agent_sessions::{Event, EventKind, TokenUsage};
use shoal_time::UnixTime;

use crate::record::Agent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub at: Option<UnixTime>,
    pub agent: Agent,
    pub turn: Option<u32>,
    pub usage: TokenUsage,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counted(HashSet<String>);

impl Extend<String> for Counted {
    fn extend<T: IntoIterator<Item = String>>(&mut self, responses: T) {
        self.0.extend(responses);
    }
}

impl Counted {
    fn first(&mut self, response: &Response) -> bool {
        (response.usage.response.as_ref()).is_none_or(|id| self.0.insert(id.clone()))
    }
}

#[derive(Debug)]
pub struct Reading {
    main: PathBuf,
    turn: u32,
    calls: HashMap<String, u32>,
    unplaced: HashMap<PathBuf, Vec<String>>,
    subagents: HashMap<PathBuf, Started>,
    open: HashMap<PathBuf, Response>,
    held: HashMap<PathBuf, Vec<Report>>,
}

#[derive(Debug)]
struct Started {
    id: String,
    call: Option<String>,
}

#[derive(Debug)]
struct Report {
    /// Where its record starts in its file.
    offset: u64,
    at: Option<UnixTime>,
    usage: TokenUsage,
}

impl Reading {
    pub fn new(main: PathBuf) -> Self {
        Self {
            main,
            turn: 0,
            calls: HashMap::new(),
            unplaced: HashMap::new(),
            subagents: HashMap::new(),
            open: HashMap::new(),
            held: HashMap::new(),
        }
    }

    /// The responses `events` complete that `counted` did not count, which
    /// it then counts. A response's reports complete it once its file
    /// reports another response; [`Self::settle`] completes the rest.
    pub fn read(&mut self, events: &[Event], counted: &mut Counted) -> Vec<Response> {
        let mut completed = Vec::new();
        for event in events {
            completed.extend(self.event(event));
        }
        new_in(completed, counted)
    }

    pub fn settle(&mut self, counted: &mut Counted) -> Vec<Response> {
        let mut open: Vec<_> = self.open.drain().collect();
        open.sort_by(|(left, _), (right, _)| left.cmp(right));
        new_in(
            open.into_iter().map(|(_, response)| response).collect(),
            counted,
        )
    }

    /// The responses of the main agent still open that `counted` did not
    /// count, of the turn that ended at `ended`: those reported in an
    /// earlier second, or at no stated time. A subagent may run on past
    /// its caller's turn, so its response waits for the report that
    /// follows it or the agent's end. One reported in the second the turn ended, or later,
    /// may belong to a turn that goes on, so it waits for the report that
    /// follows it or the next turn's end.
    pub fn settle_until(&mut self, ended: UnixTime, counted: &mut Counted) -> Vec<Response> {
        let mut settled: Vec<(PathBuf, Response)> = Vec::new();
        let main = self.main.clone();
        self.open.retain(|file, response| {
            let done = *file == main && response.at.is_none_or(|at| at < ended);
            if done {
                settled.push((file.clone(), response.clone()));
            }
            !done
        });
        settled.sort_by(|(left, _), (right, _)| left.cmp(right));
        new_in(
            settled.into_iter().map(|(_, response)| response).collect(),
            counted,
        )
    }

    /// Whether a response `file` reported is not complete yet: still open,
    /// or waiting for its subagent's turn.
    pub fn unfinished(&self, file: &Path) -> bool {
        self.open.contains_key(file) || self.held.get(file).is_some_and(|held| !held.is_empty())
    }

    /// Where each report of `file` without an ID that waits for its
    /// subagent's turn starts.
    pub fn held_without_ids(&self, file: &Path) -> Vec<u64> {
        let held = self.held.get(file).into_iter().flatten();
        let unnamed = held.filter(|report| report.usage.response.is_none());
        unnamed.map(|report| report.offset).collect()
    }

    pub fn finish(mut self, counted: &mut Counted) -> Vec<Response> {
        let completed = self.release_without_turns();
        let mut finished = new_in(completed, counted);
        finished.extend(self.settle(counted));
        finished
    }

    fn event(&mut self, event: &Event) -> Vec<Response> {
        let file = event.file.as_path();
        match &event.kind {
            EventKind::UserMessage { .. } if file == self.main => {
                self.turn += 1;
                Vec::new()
            }
            EventKind::ToolCall { id, .. } => self.called(file, id),
            EventKind::Subagent {
                id,
                tool_call,
                transcript: Some(subagent),
                ..
            } => self.started(subagent, id, tool_call.as_deref()),
            EventKind::Usage(usage) => {
                let report = Report {
                    offset: event.offset,
                    at: (event.timestamp.as_deref()).and_then(UnixTime::from_rfc3339),
                    usage: usage.clone(),
                };
                self.reported(file, report)
            }
            _ => Vec::new(),
        }
    }

    fn reported(&mut self, file: &Path, report: Report) -> Vec<Response> {
        match self.agent_of(file) {
            Some((agent, turn)) => (self.told(file, report.response(agent, Some(turn))))
                .into_iter()
                .collect(),
            None => {
                self.held.entry(file.to_owned()).or_default().push(report);
                Vec::new()
            }
        }
    }

    fn agent_of(&self, file: &Path) -> Option<(Agent, u32)> {
        if file == self.main {
            return Some((Agent::Main, self.turn));
        }
        let started = self.subagents.get(file)?;
        let turn = self.calls.get(started.call.as_ref()?)?;
        let agent = Agent::Subagent {
            id: Some(started.id.clone()),
        };
        Some((agent, *turn))
    }

    fn called(&mut self, file: &Path, call: &str) -> Vec<Response> {
        match self.agent_of(file) {
            Some((_, turn)) => self.placed(call, turn),
            None => {
                let unplaced = self.unplaced.entry(file.to_owned()).or_default();
                unplaced.push(call.to_owned());
                Vec::new()
            }
        }
    }

    fn placed(&mut self, call: &str, turn: u32) -> Vec<Response> {
        self.calls.insert(call.to_owned(), turn);
        self.release_called(call)
    }

    fn started(&mut self, file: &Path, id: &str, call: Option<&str>) -> Vec<Response> {
        let started = (self.subagents.entry(file.to_owned())).or_insert_with(|| Started {
            id: id.to_owned(),
            call: None,
        });
        if started.call.is_none() {
            started.call = call.map(str::to_owned);
        }
        self.release(file)
    }

    fn release_called(&mut self, call: &str) -> Vec<Response> {
        let mut files: Vec<PathBuf> = (self.subagents.iter())
            .filter(|(_, started)| started.call.as_deref() == Some(call))
            .map(|(file, _)| file.clone())
            .collect();
        files.sort();
        files.iter().flat_map(|file| self.release(file)).collect()
    }

    fn release(&mut self, file: &Path) -> Vec<Response> {
        let Some((agent, turn)) = self.agent_of(file) else {
            return Vec::new();
        };
        let reports = self.held.remove(file).unwrap_or_default();
        let mut released: Vec<Response> = (reports.into_iter())
            .flat_map(|report| self.told(file, report.response(agent.clone(), Some(turn))))
            .collect();
        for call in self.unplaced.remove(file).unwrap_or_default() {
            released.extend(self.placed(&call, turn));
        }
        released
    }

    fn release_without_turns(&mut self) -> Vec<Response> {
        let mut held: Vec<_> = self.held.drain().collect();
        held.sort_by(|(left, _), (right, _)| left.cmp(right));
        let mut completed = Vec::new();
        for (file, reports) in held {
            let agent = Agent::Subagent {
                id: self.subagents.get(&file).map(|started| started.id.clone()),
            };
            for report in reports {
                completed.extend(self.told(&file, report.response(agent.clone(), None)));
            }
        }
        completed
    }

    /// A response without an ID completes at once, since no report can
    /// repeat it.
    fn told(&mut self, file: &Path, response: Response) -> Option<Response> {
        if response.usage.response.is_none() {
            return Some(response);
        }
        let previous = self.open.insert(file.to_owned(), response.clone())?;
        (previous.usage.response != response.usage.response).then_some(previous)
    }
}

impl Report {
    fn response(self, agent: Agent, turn: Option<u32>) -> Response {
        Response {
            at: self.at,
            agent,
            turn,
            usage: self.usage,
        }
    }
}

fn new_in(completed: Vec<Response>, counted: &mut Counted) -> Vec<Response> {
    (completed.into_iter())
        .filter(|response| counted.first(response))
        .collect()
}

#[cfg(test)]
mod tests;
