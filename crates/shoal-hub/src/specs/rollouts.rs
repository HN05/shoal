//! The replay plays the machines, delivers each notice and
//! cancellation the decisions send at once, has the hub's own stage read
//! the target's state version, and plays the hub's restart onto the
//! release it switches to.
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use anyhow::{Context, Result};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use crate::rollouts::{
    decide::{self, Change, Decision, Moment, Request, STAGE_LIMIT, SWITCH_LIMIT, Staging, Step},
    record::{End, HubRollout},
};
use crate::time::UnixTime;

mod spec;

use spec::Spec;

const HUB: &str = "hub";
const RUNNING: i64 = 1;
const START: UnixTime = UnixTime::from_seconds(1_000_000);

enum Way {
    Downloads,
    Homebrew,
    Manual,
}

const MACHINES: [(&str, i64, Way); 3] = [
    ("laptop", 10, Way::Homebrew),
    ("desk", 30, Way::Downloads),
    ("server", 10, Way::Manual),
];

const HUB_STATE: i64 = 10;

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 12] {
    [
        ("init", init),
        ("request", request),
        ("ownStaged", own_staged),
        ("connect", connect),
        ("disconnect", disconnect),
        ("report", report),
        ("brewUpgrade", brew_upgrade),
        ("timeRunsOut", time_runs_out),
        ("hubSwitches", hub_switches),
        ("machineSwitches", machine_switches),
        ("refused", refused),
        ("switchTimeRunsOut", switch_time_runs_out),
    ]
}

#[derive(Debug, Clone, Default)]
pub struct Code {
    rollout: Option<HubRollout>,
    late: bool,
    connected: BTreeSet<MemberId>,
    notices: BTreeMap<MemberId, String>,
    upgraded: BTreeMap<MemberId, String>,
    runs: BTreeMap<MemberId, String>,
    kept: BTreeMap<MemberId, String>,
    switching: BTreeMap<MemberId, String>,
    away: BTreeSet<MemberId>,
    dark: BTreeSet<MemberId>,
    switch_late: bool,
}

fn id(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn version(release: i64) -> String {
    format!("{release}.0.0")
}

fn release(version: &str) -> i64 {
    let major = version.split('.').next().unwrap_or_default();
    major.parse().unwrap_or_default()
}

fn schema_of(release: i64) -> i64 {
    release * 10
}

impl Code {
    fn runs(&self, member: &MemberId) -> String {
        (self.runs.get(member).cloned()).unwrap_or_else(|| version(RUNNING))
    }

    fn now(&self) -> UnixTime {
        let switched = self.rollout.as_ref().and_then(|rollout| match rollout.end {
            Some(End::Switched { at }) => Some(at),
            _ => None,
        });
        match (switched, self.switch_late, self.late) {
            (Some(at), true, _) => at + SWITCH_LIMIT,
            (_, _, true) => START + STAGE_LIMIT,
            _ => START + Duration::ZERO,
        }
    }

    fn decide(&mut self, decide: impl FnOnce(Option<&HubRollout>, Moment<'_>) -> Decision) {
        let hub = id(HUB);
        let connected: Vec<MemberId> = self.connected.iter().cloned().collect();
        let moment = Moment {
            hub: &hub,
            connected: &connected,
            now: self.now(),
        };
        let decision = decide(self.rollout.as_ref(), moment);
        self.apply(decision);
    }

    fn apply(&mut self, decision: Decision) {
        match decision.record {
            Change::Keep => {}
            Change::Put(rollout) => self.rollout = Some(rollout),
            Change::Delete => self.rollout = None,
        }
        for step in decision.steps {
            match step {
                Step::StageOwn { .. } => self.late = false,
                Step::Notify { members } => {
                    let target = self.rollout.as_ref().map(|rollout| rollout.target.clone());
                    for member in members {
                        self.notices
                            .insert(member, target.clone().unwrap_or_default());
                    }
                }
                Step::Cancel { members, version } => {
                    for member in members {
                        if self.notices.get(&member) == Some(&version) {
                            self.notices.remove(&member);
                        }
                    }
                }
                Step::TellCancelled { .. } | Step::Switch => {}
            }
        }
        if self.rollout.is_none() {
            self.late = false;
        }
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn request(code: &mut Code, picks: &Picks) -> Result<()> {
    let target = version(picks.get("release")?);
    let hub = id(HUB);
    let running = code.runs(&hub);
    let request = Request {
        target: &target,
        running: &running,
        hub: &hub,
        now: START,
    };
    let decision = decide::request(code.rollout.as_ref(), request);
    code.apply(decision);
    Ok(())
}

fn own_staged(code: &mut Code, _: &Picks) -> Result<()> {
    let target = (code.rollout.as_ref())
        .map(|rollout| rollout.target.clone())
        .context("no rollout to stage")?;
    let schema = schema_of(release(&target));
    code.decide(|current, moment| {
        decide::own_staged(
            current,
            (&target, Staging::Staged { schema }),
            HUB_STATE,
            moment,
        )
    });
    Ok(())
}

fn connect(code: &mut Code, picks: &Picks) -> Result<()> {
    let member = id(&picks.get::<String>("m")?);
    code.connected.insert(member.clone());
    code.away.remove(&member);
    code.dark.remove(&member);
    let running = code.runs(&id(HUB));
    let decision = decide::connected(code.rollout.as_ref(), &member, &running);
    code.apply(decision);
    Ok(())
}

fn disconnect(code: &mut Code, picks: &Picks) -> Result<()> {
    let member = id(&picks.get::<String>("m")?);
    code.connected.remove(&member);
    code.notices.remove(&member);
    if picks.get("atRisk")? {
        code.dark.insert(member);
    }
    Ok(())
}

fn machine(member: &str) -> Result<&'static (&'static str, i64, Way)> {
    (MACHINES.iter())
        .find(|(name, ..)| *name == member)
        .with_context(|| format!("no machine {member}"))
}

/// Plays the spec's `staged`.
fn staged(code: &Code, member: &str, version: &str, fails: bool) -> Result<Stage> {
    let (_, state, way) = machine(member)?;
    let upgraded = code.upgraded.get(&id(member)).map(String::as_str);
    Ok(match way {
        _ if schema_of(release(version)) < *state => Stage::CantRead { state: *state },
        Way::Manual => Stage::WontFollow {
            why: "[machine] auto_update is off here".into(),
        },
        Way::Homebrew if upgraded == Some(version) => Stage::Staged,
        Way::Homebrew => Stage::Upgrade,
        Way::Downloads if fails => Stage::Failed {
            error: "download failed".into(),
        },
        Way::Downloads => Stage::Staged,
    })
}

fn report(code: &mut Code, picks: &Picks) -> Result<()> {
    let name: String = picks.get("m")?;
    let member = id(&name);
    let version = (code.notices.get(&member).cloned()).context("the machine holds no notice")?;
    let stage = staged(code, &name, &version, picks.get("fails")?)?;
    if matches!(machine(&name)?.2, Way::Downloads) && stage == Stage::Staged {
        code.kept.insert(member.clone(), version.clone());
    }
    code.decide(|current, moment| decide::reported(current, (&member, &version, stage), moment));
    Ok(())
}

fn brew_upgrade(code: &mut Code, picks: &Picks) -> Result<()> {
    let member = id(&picks.get::<String>("m")?);
    let version = (code.notices.get(&member).cloned()).context("the machine holds no notice")?;
    code.upgraded.insert(member, version);
    Ok(())
}

fn time_runs_out(code: &mut Code, _: &Picks) -> Result<()> {
    code.late = true;
    code.decide(decide::tick);
    Ok(())
}

fn hub_switches(code: &mut Code, _: &Picks) -> Result<()> {
    let target = (code.rollout.as_ref())
        .map(|rollout| rollout.target.clone())
        .context("no rollout to switch to")?;
    let connected: Vec<MemberId> = code.connected.iter().cloned().collect();
    for member in decide::switching(code.rollout.as_ref(), &target, &connected) {
        code.switching.insert(member.clone(), target.clone());
        code.away.insert(member);
    }
    code.runs.insert(id(HUB), target.clone());
    code.connected.clear();
    code.notices.clear();
    code.switch_late = false;
    let decision = decide::resumed(code.rollout.as_ref(), &target, code.now());
    code.apply(decision);
    Ok(())
}

fn machine_switches(code: &mut Code, picks: &Picks) -> Result<()> {
    let member = id(&picks.get::<String>("m")?);
    let version = (code.switching.remove(&member)).context("the machine has no switch")?;
    code.runs.insert(member.clone(), version);
    code.kept.remove(&member);
    Ok(())
}

/// Plays the spec's `followed`.
fn refused(code: &mut Code, picks: &Picks) -> Result<()> {
    let name: String = picks.get("m")?;
    let member = id(&name);
    let fails: bool = picks.get("fails")?;
    let (_, state, way) = machine(&name)?;
    let release = code.runs(&id(HUB));
    let follows = match way {
        _ if schema_of(self::release(&release)) < *state => false,
        Way::Downloads => code.kept.get(&member) == Some(&release) || !fails,
        Way::Homebrew => code.upgraded.get(&member) == Some(&release),
        Way::Manual => false,
    };
    if follows {
        code.runs.insert(member.clone(), release);
    }
    code.kept.remove(&member);
    code.away.remove(&member);
    code.dark.remove(&member);
    Ok(())
}

fn switch_time_runs_out(code: &mut Code, _: &Picks) -> Result<()> {
    code.switch_late = true;
    code.decide(decide::tick);
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let releases = |of: &BTreeMap<MemberId, String>| {
        (MACHINES.iter())
            .map(|(name, ..)| {
                let release = of.get(&id(name)).map_or(0, |version| release(version));
                ((*name).to_owned(), release)
            })
            .collect()
    };
    let names = |of: &BTreeSet<MemberId>| of.iter().map(ToString::to_string).collect();
    let runs = (MACHINES.iter().map(|(name, ..)| *name))
        .chain([HUB])
        .map(|name| (name.to_owned(), release(&code.runs(&id(name)))))
        .collect();
    let rollout = code.rollout.as_ref();
    Spec {
        recorded: rollout.is_some(),
        target: rollout.map_or(0, |rollout| release(&rollout.target)),
        schema_known: rollout.is_some_and(|rollout| rollout.schema.is_some()),
        stages: (rollout.iter())
            .flat_map(|rollout| &rollout.machines)
            .map(|(member, stage)| (member.to_string(), spec_stage(stage)))
            .collect(),
        end: match rollout.and_then(|rollout| rollout.end.as_ref()) {
            None => spec::End::Running,
            Some(End::Switch) => spec::End::Switching,
            Some(End::Switched { .. }) => spec::End::Switched,
            Some(End::Cancelled { member, .. }) => spec::End::Cancelled(member.to_string()),
        },
        late: code.late,
        connected: (code.connected.iter()).map(ToString::to_string).collect(),
        notices: releases(&code.notices),
        upgraded: releases(&code.upgraded),
        runs,
        kept: releases(&code.kept),
        switching: releases(&code.switching),
        away: names(&code.away),
        dark: names(&code.dark),
        switch_late: code.switch_late,
    }
}

fn spec_stage(stage: &Stage) -> spec::Stage {
    match stage {
        Stage::Staging => spec::Stage::Staging,
        Stage::Staged => spec::Stage::Staged,
        Stage::Upgrade => spec::Stage::Upgrade,
        Stage::Failed { .. } => spec::Stage::Failed,
        Stage::WontFollow { .. } => spec::Stage::WontFollow,
        Stage::CantRead { .. } => spec::Stage::CantRead,
        Stage::Runs => spec::Stage::Runs,
    }
}

#[cfg(test)]
mod tests;
