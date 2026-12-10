//! Turning the events of one agent session's files into its responses, each
//! with its turn and the agent that made it, as `docs/design/usage.md`
//! describes. It does no I/O: its caller parses the files and passes the
//! events in the order each file holds them.
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use agent_sessions::{Event, EventKind, TokenUsage};
use shoal_time::UnixTime;

use crate::record::Agent;

/// What a session told of one model response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// When the tool wrote its last report, as the report states it.
    pub at: Option<UnixTime>,
    pub agent: Agent,
    pub turn: Option<u32>,
    pub usage: TokenUsage,
}

/// The response IDs a space counted, its forks' included: a response whose
/// ID it holds counts no more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counted(HashSet<String>);

impl Extend<String> for Counted {
    fn extend<T: IntoIterator<Item = String>>(&mut self, responses: T) {
        self.0.extend(responses);
    }
}

impl Counted {
    /// Whether `response` counts: one without an ID always does, and one
    /// with an ID the first time.
    fn first(&mut self, response: &Response) -> bool {
        (response.usage.response.as_ref()).is_none_or(|id| self.0.insert(id.clone()))
    }
}

/// What one session's reading keeps between reads.
#[derive(Debug)]
pub struct Reading {
    /// The file of the session's main agent.
    main: PathBuf,
    /// The prompts the main file held so far.
    turn: u32,
    /// The turn of each tool call whose file's turn is known: the main
    /// file's, or the turn a subagent's file inherits from its start.
    calls: HashMap<String, u32>,
    /// The tool calls of each file whose subagent's turn is not known yet.
    unplaced: HashMap<PathBuf, Vec<String>>,
    /// Each other file an event tied to a subagent.
    subagents: HashMap<PathBuf, Started>,
    /// Each file's latest response, which a later report of it replaces.
    open: HashMap<PathBuf, Response>,
    /// The reports of each file whose subagent's turn is not known yet, in
    /// file order.
    held: HashMap<PathBuf, Vec<Report>>,
}

/// A subagent and the call that started it.
#[derive(Debug)]
struct Started {
    id: String,
    call: Option<String>,
}

/// A usage a file reported, before its agent and turn are known.
#[derive(Debug)]
struct Report {
    /// Where its record starts in its file.
    offset: u64,
    at: Option<UnixTime>,
    usage: TokenUsage,
}

impl Reading {
    /// The reading of a session whose main agent writes `main`.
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

    /// The responses still open that `counted` did not count, once their
    /// turn has ended and no report can follow.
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

    /// The responses of the session's end, once its agent has exited: those
    /// still open, and those of subagents whose turn it never told, with
    /// none.
    pub fn finish(mut self, counted: &mut Counted) -> Vec<Response> {
        let completed = self.release_without_turns();
        let mut finished = new_in(completed, counted);
        finished.extend(self.settle(counted));
        finished
    }

    /// The responses `event` completes.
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

    /// The responses `report`, a usage of `file`, completes; none while
    /// the turn of its subagent is not known.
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

    /// The agent that writes `file` and the turn its responses answer, once
    /// known.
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

    /// The responses that `call`, a tool call of `file`, places: those of
    /// the subagents it started. A call of a subagent whose turn is not
    /// known waits for it.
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

    /// Records that `call` was made in `turn`, and the responses of the
    /// subagents it started that then complete.
    fn placed(&mut self, call: &str, turn: u32) -> Vec<Response> {
        self.calls.insert(call.to_owned(), turn);
        self.release_called(call)
    }

    /// Ties `file` to the subagent `id` that `call` started, and the
    /// responses that then complete.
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

    /// The responses of the files whose subagent `call` started, which
    /// held reports while its turn was not known.
    fn release_called(&mut self, call: &str) -> Vec<Response> {
        let mut files: Vec<PathBuf> = (self.subagents.iter())
            .filter(|(_, started)| started.call.as_deref() == Some(call))
            .map(|(file, _)| file.clone())
            .collect();
        files.sort();
        files.iter().flat_map(|file| self.release(file)).collect()
    }

    /// The responses of the reports `file` held, once its agent and turn
    /// are known, and those of the subagents its calls started.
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

    /// The responses of every report still held, as their subagent's
    /// without a turn.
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

    /// The response that `response`, a report of `file`, completes: the
    /// one it kept open for `file`, unless `response` reports the same
    /// response again and replaces it. A response without an ID completes
    /// at once, since no report can repeat it.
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

/// The responses of `completed` that `counted` did not count, which it then
/// counts.
fn new_in(completed: Vec<Response>, counted: &mut Counted) -> Vec<Response> {
    (completed.into_iter())
        .filter(|response| counted.first(response))
        .collect()
}

#[cfg(test)]
mod tests;
