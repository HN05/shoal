//! Replays `specs/worktree_sync.qnt` against `worktree_sync::decide`: the
//! home, two writable replicas and a read-only one, each file's content a
//! number.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};

use crate::worktree_sync::decide::{
    self, Change, Leaving, Outcome, Synced, Taken, Taking, Version,
};

mod spec;

use spec::Spec;

const HOME: &str = "home";
const READER: &str = "r3";
const REPLICAS: [&str; 3] = ["r1", "r2", READER];
const FIRST_CONTENTS: [(&str, i64); 2] = [("a", 1), ("b", 2)];

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 12] {
    [
        ("init", init),
        ("save", save),
        ("homeScan", home_scan),
        ("send", send),
        ("receive", receive),
        ("applyAnswer", apply_answer),
        ("dropRound", drop_round),
        ("homeGoes", home_goes),
        ("homeReturns", home_returns),
        ("startWait", start_wait),
        ("ack", ack),
        ("ackArrives", ack_arrives),
    ]
}

type Files<T> = BTreeMap<String, T>;

#[derive(Debug, Clone, Default)]
struct Request {
    seen: Version,
    held_back: BTreeSet<String>,
    changes: Files<Change<i64>>,
}

#[derive(Debug, Clone, Default)]
struct Answer {
    seq: Version,
    outcomes: Files<Outcome<i64>>,
    updates: Files<Synced<i64>>,
}

#[derive(Debug, Clone, Default)]
enum Round {
    #[default]
    Idle,
    Asked(Request),
    Answered(Request, Answer),
}

#[derive(Debug, Clone)]
struct Replica {
    disk: Files<i64>,
    synced: Files<Synced<i64>>,
    seen: Version,
    held_back: BTreeSet<String>,
    round: Round,
    kept: BTreeSet<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    NoWait,
    SourceRound,
    AwaitAck,
    Acked,
    Done,
}

#[derive(Debug, Clone)]
struct Wait {
    phase: Phase,
    source: String,
    dest: String,
    target: Version,
    saved: BTreeSet<i64>,
    conflict: bool,
    acked: BTreeSet<String>,
    not_applied: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub struct Code {
    home_online: bool,
    home_seq: Version,
    home_disk: Files<i64>,
    home_files: Files<Synced<i64>>,
    taken: BTreeMap<String, Files<Taken<i64>>>,
    replicas: BTreeMap<String, Replica>,
    wait: Wait,
    next_content: i64,
}

fn first_contents() -> Files<i64> {
    (FIRST_CONTENTS.iter())
        .map(|(path, content)| ((*path).to_owned(), *content))
        .collect()
}

fn no_wait() -> Wait {
    Wait {
        phase: Phase::NoWait,
        source: HOME.to_owned(),
        dest: HOME.to_owned(),
        target: 0,
        saved: BTreeSet::new(),
        conflict: false,
        acked: BTreeSet::new(),
        not_applied: BTreeSet::new(),
    }
}

impl Default for Code {
    fn default() -> Self {
        let first: Files<Synced<i64>> = (first_contents().into_iter())
            .map(|(path, content)| {
                (
                    path,
                    Synced {
                        content,
                        version: 0,
                    },
                )
            })
            .collect();
        let replica = Replica {
            disk: first_contents(),
            synced: first.clone(),
            seen: 0,
            held_back: BTreeSet::new(),
            round: Round::Idle,
            kept: BTreeSet::new(),
        };
        Self {
            home_online: true,
            home_seq: 0,
            home_disk: first_contents(),
            home_files: first,
            taken: REPLICAS.map(|r| (r.to_owned(), Files::new())).into(),
            replicas: REPLICAS.map(|r| (r.to_owned(), replica.clone())).into(),
            wait: no_wait(),
            next_content: 3,
        }
    }
}

impl Code {
    fn replica(&mut self, name: &str) -> Result<&mut Replica> {
        self.replicas.get_mut(name).context("no such replica")
    }

    /// The home's watcher, or a round that reaches it, takes its own saves.
    fn scan_home(&mut self) {
        let changed: BTreeSet<String> = (self.home_disk.iter())
            .filter(|(path, content)| self.home_files[*path].content != **content)
            .map(|(path, _)| path.clone())
            .collect();
        let Some(version) = decide::own_change_set(self.home_seq, &changed) else {
            return;
        };
        for path in changed {
            let content = self.home_disk[&path];
            self.home_files.insert(path, Synced { content, version });
        }
        self.home_seq = version;
    }

    fn scan_replica(&mut self, name: &str) -> Result<()> {
        let online = self.home_online;
        let replica = self.replica(name)?;
        ensure!(matches!(replica.round, Round::Idle), "a round runs already");
        let changed: Vec<String> = (replica.disk.iter())
            .filter(|(path, content)| replica.synced[*path].content != **content)
            .map(|(path, _)| path.clone())
            .collect();
        let mut changes = Files::new();
        for path in changed {
            let synced = &replica.synced[&path];
            match decide::leaving(name != READER) {
                Leaving::Send => {
                    let change = Change {
                        content: replica.disk[&path],
                        based_on: synced.version,
                    };
                    changes.insert(path, change);
                }
                Leaving::Refuse => {
                    replica.kept.insert(replica.disk[&path]);
                    let content = synced.content;
                    replica.disk.insert(path, content);
                }
            }
        }
        let request = Request {
            seen: replica.seen,
            held_back: replica.held_back.clone(),
            changes,
        };
        replica.round = match online {
            true => Round::Asked(request),
            false => Round::Idle,
        };
        Ok(())
    }
}

fn picked(picks: &Picks, name: &str) -> Result<String> {
    picks.get(name)
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn save(code: &mut Code, picks: &Picks) -> Result<()> {
    let (machine, file) = (picked(picks, "m")?, picked(picks, "f")?);
    let content = code.next_content;
    code.next_content += 1;
    match machine.as_str() {
        HOME => code.home_disk.insert(file, content),
        replica => code.replica(replica)?.disk.insert(file, content),
    };
    Ok(())
}

fn home_scan(code: &mut Code, _: &Picks) -> Result<()> {
    code.scan_home();
    Ok(())
}

fn send(code: &mut Code, picks: &Picks) -> Result<()> {
    code.scan_replica(&picked(picks, "r")?)
}

fn receive(code: &mut Code, picks: &Picks) -> Result<()> {
    let name = picked(picks, "r")?;
    ensure!(code.home_online, "the home is offline");
    let Round::Asked(request) = code.replica(&name)?.round.clone() else {
        anyhow::bail!("no request in flight");
    };
    let files = &code.home_files;
    let current = |path: &str| files[path].clone();
    let taken = code.taken.entry(name.clone()).or_default();
    let received = decide::received(code.home_seq, current, taken, &request.changes);
    let unwritten = (received.applied.keys())
        .filter(|path| code.home_disk[*path] != files[*path].content)
        .cloned()
        .collect();
    let received = decide::written(received, code.home_seq, &unwritten, current);
    for (path, content) in &received.applied {
        let synced = Synced {
            content: *content,
            version: received.seq,
        };
        code.home_files.insert(path.clone(), synced);
        code.home_disk.insert(path.clone(), *content);
        let change = request.changes[path].clone();
        let version = received.seq;
        taken.insert(path.clone(), Taken { change, version });
    }
    code.home_seq = received.seq;
    let versions = (code.home_files.iter()).map(|(path, synced)| (path, &synced.version));
    let updates = (decide::updates(versions, request.seen, &request.held_back).into_iter())
        .map(|path| {
            let synced = code.home_files[&path].clone();
            (path, synced)
        })
        .collect();
    let answer = Answer {
        seq: received.seq,
        outcomes: received.outcomes,
        updates,
    };
    code.replica(&name)?.round = Round::Answered(request, answer);
    Ok(())
}

fn apply_answer(code: &mut Code, picks: &Picks) -> Result<()> {
    let name = picked(picks, "r")?;
    let replica = code.replica(&name)?;
    let Round::Answered(request, answer) = std::mem::take(&mut replica.round) else {
        anyhow::bail!("no answer to apply");
    };
    let mut lost = BTreeSet::new();
    let paths: Vec<String> = replica.disk.keys().cloned().collect();
    for path in paths {
        let sent = request.changes.get(&path).map(|change| &change.content);
        let outcome = answer.outcomes.get(&path);
        if let (Some(Outcome::SetAside(_)), Some(sent)) = (outcome, sent) {
            lost.insert(*sent);
        }
        let update = answer.updates.get(&path);
        let incoming = match decide::taking(sent, outcome, update) {
            None => continue,
            Some(Taking::Record(incoming)) => incoming,
            Some(Taking::Write(incoming)) => {
                let last = &replica.synced[&path].content;
                let on_disk = replica.disk[&path];
                let replaceable = decide::replaceable(last, sent, None);
                if on_disk != incoming.content && !replaceable.contains(&on_disk) {
                    replica.held_back.insert(path);
                    continue;
                }
                replica.disk.insert(path.clone(), incoming.content);
                incoming
            }
        };
        replica.synced.insert(path.clone(), incoming);
        replica.held_back.remove(&path);
    }
    replica.seen = answer.seq;
    replica.kept.extend(lost.iter().copied());
    let wait = &mut code.wait;
    if wait.phase == Phase::SourceRound && wait.source == name {
        wait.phase = match wait.dest == HOME {
            true => Phase::Done,
            false => Phase::AwaitAck,
        };
        wait.target = answer.seq;
        wait.conflict = !lost.is_disjoint(&wait.saved);
    }
    Ok(())
}

fn drop_round(code: &mut Code, picks: &Picks) -> Result<()> {
    code.replica(&picked(picks, "r")?)?.round = Round::Idle;
    Ok(())
}

fn home_goes(code: &mut Code, _: &Picks) -> Result<()> {
    code.home_online = false;
    Ok(())
}

fn home_returns(code: &mut Code, _: &Picks) -> Result<()> {
    code.home_online = true;
    Ok(())
}

fn start_wait(code: &mut Code, picks: &Picks) -> Result<()> {
    let (source, dest) = (picked(picks, "src")?, picked(picks, "dst")?);
    let mut wait = Wait {
        source: source.clone(),
        dest,
        ..no_wait()
    };
    if source == HOME {
        code.scan_home();
        wait.phase = Phase::AwaitAck;
        wait.target = code.home_seq;
    } else {
        let replica = code.replica(&source)?;
        wait.saved = (replica.disk.iter())
            .filter(|(path, content)| replica.synced[*path].content != **content)
            .map(|(_, content)| *content)
            .collect();
        code.scan_replica(&source)?;
        wait.phase = Phase::SourceRound;
    }
    code.wait = wait;
    Ok(())
}

fn ack(code: &mut Code, _: &Picks) -> Result<()> {
    let target = code.wait.target;
    let dest = code
        .replicas
        .get(&code.wait.dest)
        .context("no destination")?;
    ensure!(
        dest.seen >= target,
        "the destination has not seen the target"
    );
    let version_of = |path: &str| dest.synced[path].version;
    code.wait.acked = decide::not_applied(&dest.held_back, version_of, target);
    code.wait.phase = Phase::Acked;
    Ok(())
}

fn ack_arrives(code: &mut Code, picks: &Picks) -> Result<()> {
    let lost: bool = picks.get("lost")?;
    let wait = &mut code.wait;
    ensure!(wait.phase == Phase::Acked, "no acknowledgment in flight");
    if lost {
        wait.phase = Phase::AwaitAck;
    } else {
        wait.phase = Phase::Done;
        wait.not_applied = wait.acked.clone();
    }
    Ok(())
}

fn version(version: Version) -> i64 {
    i64::try_from(version).unwrap_or(i64::MAX)
}

fn synced(synced: &Synced<i64>) -> spec::Synced {
    spec::Synced {
        content: synced.content,
        version: version(synced.version),
    }
}

fn change(change: &Change<i64>) -> spec::Change {
    spec::Change {
        content: change.content,
        based_on: version(change.based_on),
    }
}

fn round(round: &Round) -> spec::Round {
    let (stage, request, answer) = match round {
        Round::Idle => (spec::Stage::Idle, None, None),
        Round::Asked(request) => (spec::Stage::Asked, Some(request), None),
        Round::Answered(request, answer) => (spec::Stage::Answered, Some(request), Some(answer)),
    };
    let request = request.map_or_else(spec::Request::default, |request| spec::Request {
        seen: version(request.seen),
        held_back: request.held_back.clone(),
        changes: (request.changes.iter())
            .map(|(path, made)| (path.clone(), change(made)))
            .collect(),
    });
    let answer = answer.map_or_else(spec::Answer::default, |answer| spec::Answer {
        seq: version(answer.seq),
        outcomes: (answer.outcomes.iter())
            .map(|(path, outcome)| {
                let outcome = match outcome {
                    Outcome::Applied(at) => spec::Outcome::Applied(version(*at)),
                    Outcome::SetAside(current) => spec::Outcome::SetAside(synced(current)),
                };
                (path.clone(), outcome)
            })
            .collect(),
        updates: (answer.updates.iter())
            .map(|(path, update)| (path.clone(), synced(update)))
            .collect(),
    });
    spec::Round {
        stage,
        request,
        answer,
    }
}

fn phase(phase: Phase) -> spec::Phase {
    match phase {
        Phase::NoWait => spec::Phase::NoWait,
        Phase::SourceRound => spec::Phase::SourceRound,
        Phase::AwaitAck => spec::Phase::AwaitAck,
        Phase::Acked => spec::Phase::Acked,
        Phase::Done => spec::Phase::Done,
    }
}

fn per_replica<T>(code: &Code, of: impl Fn(&Replica) -> T) -> BTreeMap<String, T> {
    (code.replicas.iter())
        .map(|(name, replica)| (name.clone(), of(replica)))
        .collect()
}

fn synced_files(files: &Files<Synced<i64>>) -> BTreeMap<String, spec::Synced> {
    (files.iter())
        .map(|(path, file)| (path.clone(), synced(file)))
        .collect()
}

fn observe(code: &Code) -> Spec {
    let wait = &code.wait;
    Spec {
        home_online: code.home_online,
        home_seq: version(code.home_seq),
        home_disk: code.home_disk.clone(),
        home_files: synced_files(&code.home_files),
        taken: (code.taken.iter())
            .map(|(name, files)| {
                let files = (files.iter())
                    .map(|(path, taken)| {
                        let taken = spec::Taken {
                            change: change(&taken.change),
                            version: version(taken.version),
                        };
                        (path.clone(), taken)
                    })
                    .collect();
                (name.clone(), files)
            })
            .collect(),
        disk: per_replica(code, |replica| replica.disk.clone()),
        synced: per_replica(code, |replica| synced_files(&replica.synced)),
        seen: per_replica(code, |replica| version(replica.seen)),
        held_back: per_replica(code, |replica| replica.held_back.clone()),
        round: per_replica(code, |replica| round(&replica.round)),
        kept: per_replica(code, |replica| replica.kept.clone()),
        wait: spec::Wait {
            phase: phase(wait.phase),
            source: wait.source.clone(),
            dest: wait.dest.clone(),
            target: version(wait.target),
            saved: wait.saved.clone(),
            conflict: wait.conflict,
            acked: wait.acked.clone(),
            not_applied: wait.not_applied.clone(),
        },
    }
}

#[cfg(test)]
mod tests;
