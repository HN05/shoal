//! Replays the traces of `specs/operations.qnt` against the ledger and the
//! stand-in's effects on real files. The replay plays the callers, systemd,
//! root and whoever replaces a file.
use std::{collections::BTreeSet, fs, path::PathBuf};

use anyhow::{Context, Result, bail, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_privileged_protocol::RunId;

use crate::{
    ledger::{Known, Ledger, Outcome},
    operations::{Operations as _, Performed, User},
    policy::Policy,
    stand_in::{Files, Grants, Plan, Record, Request, Site, run},
    trusted_files::Owner,
};

mod spec;

use spec::{Spec, Step, Target};

const USER: u32 = 1000;
const RUNS: [&str; 5] = ["make", "guard", "remove", "removeToo", "release"];
const MAKES: [&str; 2] = ["make", "guard"];
/// What a file holds that somebody put in the place of the service's.
const FOREIGN: &str = "foreign";

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 13] {
    [
        ("init", init),
        ("ask", ask),
        ("activate", activate),
        ("answer", answer),
        ("plan", plan),
        ("recover", recover),
        ("resume", resume),
        ("perform", perform),
        ("settle", settle),
        ("crash", crash),
        ("idleExit", idle_exit),
        ("substitute", substitute),
        ("setPolicy", set_policy),
    ]
}

pub struct Code {
    site: Site,
    ledger: Ledger<Request, Plan, Record>,
    attempt: Option<Attempt>,
    waiting: BTreeSet<&'static str>,
    running: bool,
    restart_due: bool,
    made: [i64; 2],
}

struct Attempt {
    run: &'static str,
    plan: Plan,
    ended: Option<Performed<Record>>,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            site: Site::serving(&[USER]),
            ledger: Ledger::default(),
            attempt: None,
            waiting: BTreeSet::new(),
            running: false,
            restart_due: false,
            made: [0; 2],
        }
    }
}

impl Code {
    fn policy(&self) -> Result<Policy<Grants>> {
        Policy::load(&self.site.policy(), Owner::this_user())
    }

    fn with_user<T>(&self, then: impl FnOnce(&User<Files>) -> T) -> Result<T> {
        let policy = self.policy()?;
        let grants = policy.grants(USER).context("the policy denies the user")?;
        Ok(then(&User {
            uid: USER,
            grants,
            records: self.ledger.records(),
        }))
    }

    fn known(&self, name: &str) -> Result<Known<Plan>> {
        let known = self.ledger.known(&id(name), &request(name));
        known.map_err(anyhow::Error::msg)
    }

    fn decide(&self, name: &str) -> Result<Result<Plan, String>> {
        self.with_user(|user| Files::default().plan(user, &id(name), &request(name)))
    }

    fn file(&self, make: &str) -> PathBuf {
        self.site.files(USER).join(make)
    }

    fn target(&self, make: &str) -> Target {
        match fs::read_to_string(self.file(make)) {
            Err(_) => Target::Nothing,
            Ok(text) if text == FOREIGN => Target::Foreign,
            Ok(_) => Target::Ours,
        }
    }

    fn obliged(&self) -> bool {
        let mut records = self.ledger.records().values();
        records.any(|record| Files::default().obliges(record))
    }

    fn begin(&mut self, name: &'static str, plan: Plan) {
        self.attempt = Some(Attempt {
            run: name,
            plan,
            ended: None,
        });
    }
}

/// A run's ID, which has no capitals.
fn id(name: &str) -> RunId {
    run(&name.to_lowercase())
}

fn request(name: &str) -> Request {
    match name {
        "make" => Request::Make { guarded: false },
        "guard" => Request::Make { guarded: true },
        "release" => Request::Remove {
            record: id("guard"),
        },
        _ => Request::Remove { record: id("make") },
    }
}

fn picked(picks: &Picks, name: &str) -> Result<&'static str> {
    let picked: String = picks.get(name)?;
    let known = RUNS.into_iter().find(|run| *run == picked);
    known.with_context(|| format!("no run {picked}"))
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn ask(code: &mut Code, picks: &Picks) -> Result<()> {
    code.waiting.insert(picked(picks, "r")?);
    Ok(())
}

fn activate(code: &mut Code, _: &Picks) -> Result<()> {
    code.running = true;
    code.restart_due = false;
    Ok(())
}

fn answer(code: &mut Code, picks: &Picks) -> Result<()> {
    let name = picked(picks, "r")?;
    if code.policy()?.grants(USER).is_some() {
        match code.known(name)? {
            Known::Settled(_) => {}
            Known::New => ensure!(code.decide(name)?.is_err(), "the run has a plan"),
            Known::Interrupted(_) => bail!("the run waits for another attempt"),
        }
    }
    code.waiting.remove(name);
    Ok(())
}

fn plan(code: &mut Code, picks: &Picks) -> Result<()> {
    let name = picked(picks, "r")?;
    ensure!(code.known(name)? == Known::New, "the ledger knows the run");
    let plan = code.decide(name)?.map_err(anyhow::Error::msg)?;
    (code.ledger)
        .plan(id(name), request(name), plan.clone())
        .map_err(anyhow::Error::msg)?;
    code.waiting.remove(name);
    code.begin(name, plan);
    Ok(())
}

fn recover(code: &mut Code, picks: &Picks) -> Result<()> {
    let name = picked(picks, "r")?;
    let plan = (code.ledger.recover(&id(name))).context("the run waits for its caller")?;
    code.begin(name, plan);
    Ok(())
}

fn resume(code: &mut Code, picks: &Picks) -> Result<()> {
    let name = picked(picks, "r")?;
    let Known::Interrupted(plan) = code.known(name)? else {
        bail!("the run waits for no attempt")
    };
    code.waiting.remove(name);
    code.begin(name, plan);
    Ok(())
}

fn perform(code: &mut Code, _: &Picks) -> Result<()> {
    let mut attempt = code.attempt.take().context("no attempt")?;
    let before = MAKES.map(|make| code.target(make));
    // The spec lets root revoke a user during an attempt, whose policy was read
    // as the attempt began.
    let granted = code.policy()?.grants(USER).is_some();
    code.site.write_policy(&[USER]);
    let ended = code.with_user(|user| Files::default().perform(user, &attempt.plan))?;
    if !granted {
        code.site.write_policy(&[]);
    }
    for (index, make) in MAKES.into_iter().enumerate() {
        let appeared = before[index] == Target::Nothing && code.target(make) != Target::Nothing;
        code.made[index] += i64::from(appeared);
    }
    attempt.ended = Some(ended);
    code.attempt = Some(attempt);
    Ok(())
}

fn settle(code: &mut Code, _: &Picks) -> Result<()> {
    let attempt = code.attempt.take().context("no attempt")?;
    let ended = match attempt.ended.context("the attempt has no effect yet")? {
        Performed::Done(change) => Ok(change),
        Performed::Rejected(why) => Err(why),
        Performed::Unsettled(why) => bail!("unsettled: {why}"),
    };
    code.ledger.settle(&id(attempt.run), ended);
    Ok(())
}

/// The next process has only what the ledger's file holds.
fn crash(code: &mut Code, _: &Picks) -> Result<()> {
    code.ledger = serde_json::from_str(&serde_json::to_string(&code.ledger)?)?;
    code.attempt = None;
    code.running = false;
    code.restart_due = true;
    Ok(())
}

fn idle_exit(code: &mut Code, _: &Picks) -> Result<()> {
    ensure!(!code.obliged(), "a record needs the service");
    code.running = false;
    Ok(())
}

/// The new file exists beside the old, so they differ in their inodes.
fn substitute(code: &mut Code, picks: &Picks) -> Result<()> {
    let make = picked(picks, "replaced")?;
    let staged = code.file("staged");
    fs::write(&staged, FOREIGN)?;
    fs::rename(staged, code.file(make))?;
    Ok(())
}

fn set_policy(code: &mut Code, picks: &Picks) -> Result<()> {
    match picks.get("allows")? {
        true => code.site.write_policy(&[USER]),
        false => code.site.write_policy(&[]),
    }
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let step = |name: &str| match code.known(name) {
        Ok(Known::New) => Step::Unknown,
        Ok(Known::Interrupted(_)) => Step::Planned,
        Ok(Known::Settled(Outcome::Done)) => Step::SettledDone,
        Ok(Known::Settled(Outcome::Rejected(_))) => Step::SettledRejected,
        Err(error) => panic!("the ledger refuses the run {name}: {error}"),
    };
    let owned = |name: &str| name.to_owned();
    let recoverable = code.ledger.recoverable();
    let left_to_caller =
        |name: &&str| step(name) == Step::Planned && !recoverable.contains(&id(name));
    let recorded = |make: &&str| code.ledger.records().contains_key(&id(make));
    Spec {
        steps: RUNS.map(|name| (owned(name), step(name))).into(),
        left_to_caller: RUNS.into_iter().filter(left_to_caller).map(owned).collect(),
        records: MAKES.into_iter().filter(recorded).map(owned).collect(),
        attempt: observed_attempt(code.attempt.as_ref()),
        target: MAKES.map(|make| (owned(make), code.target(make))).into(),
        waiting: code.waiting.iter().copied().map(owned).collect(),
        running: code.running,
        restart_due: code.restart_due,
        permitted: code
            .policy()
            .is_ok_and(|policy| policy.grants(USER).is_some()),
        made: [
            (owned(MAKES[0]), code.made[0]),
            (owned(MAKES[1]), code.made[1]),
        ]
        .into(),
        // The spec's own check of an effect it never allows.
        foreign_removed: false,
    }
}

fn observed_attempt(attempt: Option<&Attempt>) -> spec::Attempt {
    let Some(Attempt { run, ended, .. }) = attempt else {
        return spec::Attempt::Idle;
    };
    let run = (*run).to_owned();
    match ended {
        None => spec::Attempt::Recorded(run),
        Some(Performed::Rejected(_)) => spec::Attempt::Mismatched(run),
        Some(_) => spec::Attempt::Affected(run),
    }
}

#[cfg(test)]
mod tests;
