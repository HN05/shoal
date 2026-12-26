//! The replay of `specs/handed_runs.qnt` against the changes a run's
//! record goes through. The replay plays the agent, its clients, the runner
//! and the daemon's watch, which the spec models besides the record.
use std::{path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use shoal_core::test_support::replay::{Action, REPLAY_TRACES, Replay, corpus};

use crate::handed_runs::tests::{RESULT, ended_lost, hand_over_carries, observed, running};
use crate::handed_runs::{
    Delivery, StoredRun, cancelled_by_leaving, carried, ended_with, kept_for_stop, missed_sent,
    released, uncarried,
};
use crate::time::UnixTime;
use shoal_protocol::handed_runs::RunResult;

/// The spec's variable, a record. A Quint sum type is a `tag` with a
/// `value`, an empty tuple for each variant here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Spec {
    s: State,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    running: bool,
    runner: bool,
    written: bool,
    reported: bool,
    lost: bool,
    handing: bool,
    recorded: bool,
    watched: bool,
    followers: i64,
    kept: bool,
    kept_by_stop: bool,
    cancelled: bool,
    stop_cancelled: bool,
    delivery: SpecDelivery,
    ended_idle: bool,
    agent: Agent,
    informed: bool,
    carried: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
enum Agent {
    Working,
    Idle,
    Stopping,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
enum SpecDelivery {
    Pending,
    ToFollower,
    ToAgent,
    Carried,
}

/// The run's record, and what the replay plays around it: the spec's
/// state, whose `running`, `lost`, `kept`, `delivery` and `ended_idle` the
/// record decides, when the agent's turn ended, and the clock.
#[derive(Clone)]
struct Code {
    played: State,
    run: StoredRun,
    idle_since: Option<UnixTime>,
    now: UnixTime,
}

impl Code {
    fn start() -> Self {
        Self {
            played: State {
                running: true,
                runner: true,
                written: false,
                reported: false,
                lost: false,
                handing: true,
                recorded: false,
                watched: false,
                followers: 0,
                kept: false,
                kept_by_stop: false,
                cancelled: false,
                stop_cancelled: false,
                delivery: SpecDelivery::Pending,
                ended_idle: false,
                agent: Agent::Working,
                informed: false,
                carried: false,
            },
            run: running(),
            idle_since: None,
            now: UnixTime::from_seconds(1_797_100_000),
        }
    }

    /// The run ends now, as its runner reports or the daemon's watch
    /// decides. The agent reads a result a client passes on in a turn.
    /// The run is its space's here again, as a stay or a restart gives it
    /// back, and the agent receives a result the hand-over's stop ended.
    fn give_back(&mut self) {
        let sent = matches!(observed(&self.run).1, Some((Delivery::Carried, _)));
        self.run = uncarried(&self.run).unwrap_or_else(|| self.run.clone());
        self.played.informed |= sent;
    }

    /// The run ends with `result`, none for a lost run.
    fn end(&mut self, result: Option<RunResult>) {
        let followed = self.played.followers > 0;
        if let Some(ended) = ended_with(&self.run, result, (followed, self.now)) {
            self.run = ended;
            let delivered = observed(&self.run).1.map(|(delivery, _)| delivery);
            self.played.informed = delivered == Some(Delivery::Update)
                || (self.played.agent == Agent::Working && delivered != Some(Delivery::Carried));
        }
    }

    /// The daemon ends the run with the result its runner wrote, or as
    /// lost.
    fn notice(&mut self) {
        self.end(self.played.written.then_some(RESULT));
    }

    fn observe(&self) -> Spec {
        let (kept, ended) = observed(&self.run);
        let delivery = match ended {
            None => SpecDelivery::Pending,
            Some((Delivery::Follower, _)) => SpecDelivery::ToFollower,
            Some((Delivery::Update, _)) => SpecDelivery::ToAgent,
            Some((Delivery::Carried, _)) => SpecDelivery::Carried,
        };
        let ended_idle = match (ended, self.idle_since) {
            (Some((_, at)), Some(since)) => at >= since,
            _ => false,
        };
        Spec {
            s: State {
                running: ended.is_none(),
                lost: ended_lost(&self.run),
                kept,
                delivery,
                ended_idle,
                carried: hand_over_carries(&self.run),
                ..self.played.clone()
            },
        }
    }
}

fn replay() -> Replay<Code, Spec> {
    let actions: [(&str, Action<Code>); 17] = [
        ("init", |code, _| {
            *code = Code::start();
            Ok(())
        }),
        ("record", |code, _| {
            tick(code);
            code.played.handing = false;
            code.played.recorded = true;
            code.played.watched = true;
            Ok(())
        }),
        ("follow", |code, _| {
            tick(code);
            code.played.followers += 1;
            Ok(())
        }),
        ("leave", |code, _| {
            tick(code);
            let last = code.played.followers == 1;
            code.played.cancelled |= last && cancelled_by_leaving(&code.run);
            code.played.followers -= 1;
            Ok(())
        }),
        ("turnEnds", |code, _| {
            tick(code);
            code.played.agent = Agent::Idle;
            code.idle_since = Some(code.now);
            Ok(())
        }),
        ("turnStarts", |code, _| {
            tick(code);
            code.played.agent = Agent::Working;
            code.played.informed |= observed(&code.run).1.is_some();
            code.idle_since = None;
            Ok(())
        }),
        ("stop", |code, _| {
            tick(code);
            code.played.agent = Agent::Stopping;
            let kept = kept_for_stop(&code.run);
            code.played.kept_by_stop = kept.is_some();
            code.run = kept.unwrap_or_else(|| code.run.clone());
            Ok(())
        }),
        ("stopFails", |code, _| {
            tick(code);
            code.played.agent = Agent::Idle;
            if code.played.kept_by_stop
                && let Some(run) = released(&code.run)
            {
                code.run = run;
            }
            code.played.kept_by_stop = false;
            Ok(())
        }),
        ("stopDelivered", |code, _| {
            tick(code);
            let followed = code.played.followers > 0;
            code.played.stop_cancelled |= followed && cancelled_by_leaving(&code.run);
            code.played.followers = 0;
            code.played.agent = Agent::Stopped;
            code.played.kept_by_stop = false;
            if let Some(run) = missed_sent(&code.run, code.idle_since) {
                code.run = run;
                code.played.informed = true;
            }
            Ok(())
        }),
        ("restore", |code, _| {
            tick(code);
            code.played.agent = Agent::Working;
            code.idle_since = None;
            Ok(())
        }),
        ("write", |code, _| {
            tick(code);
            code.played.written = true;
            Ok(())
        }),
        ("report", |code, _| {
            tick(code);
            code.end(Some(RESULT));
            code.played.runner = false;
            code.played.reported = true;
            Ok(())
        }),
        ("die", |code, _| {
            tick(code);
            code.played.runner = false;
            Ok(())
        }),
        ("notice", |code, _| {
            tick(code);
            code.notice();
            Ok(())
        }),
        ("restart", |code, _| {
            tick(code);
            code.give_back();
            if observed(&code.run).1.is_none() && code.played.handing {
                code.notice();
            } else {
                code.played.watched = code.played.recorded;
            }
            code.played.handing = false;
            Ok(())
        }),
        ("carry", |code, _| {
            tick(code);
            code.run = carried(&code.run).unwrap_or_else(|| code.run.clone());
            Ok(())
        }),
        ("stay", |code, _| {
            tick(code);
            code.give_back();
            Ok(())
        }),
    ];
    Replay::new(Code::start, Code::observe, actions)
}

/// Each step happens a second after the one before.
fn tick(code: &mut Code) {
    code.now = code.now + Duration::from_secs(1);
}

#[test]
fn handed_run_traces_replay_against_the_run_s_changes() {
    replay().corpus(&corpus("handed_runs").unwrap()).unwrap();
}

#[test]
#[ignore = "scripts/spec_traces.py fresh runs it"]
fn fresh_traces_replay() {
    let traces = std::env::var_os(REPLAY_TRACES).unwrap();
    replay().dir(Path::new(&traces)).unwrap();
}
