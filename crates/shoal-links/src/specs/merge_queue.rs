//! The replay plays the forge, CI and the caller that builds the candidates
//! the decision asks for; only the decision is the code under test.
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};

use crate::merge_queue::step::Step;

mod caller;
mod forge;
mod spec;

use spec::{Branch, Checks, Label, PrState, Queue, Record, Spec};

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 19] {
    [
        ("init", init),
        ("decide", decide),
        ("act", act),
        ("restart", restart),
        ("refused", refused),
        ("labelAdded", forge::label_added),
        ("labelRemoved", forge::label_removed),
        ("prPushed", forge::pr_pushed),
        ("ownChecksFinish", forge::own_checks_finish),
        ("defaultMoved", forge::default_moved),
        ("ciFinishes", forge::ci_finishes),
        ("ciRerunPasses", forge::ci_rerun_passes),
        ("runEnds", forge::run_ends),
        ("runCancelled", forge::run_cancelled),
        ("queueForged", forge::queue_forged),
        ("queueBranchMoved", forge::queue_branch_moved),
        ("readFails", forge::read_fails),
        ("readRecovers", forge::read_recovers),
        ("recordLost", forge::record_lost),
    ]
}

const PRS: [i64; 3] = [1, 2, 3];

fn empty() -> Queue {
    Queue {
        branch: Branch::NoBranch,
        record: Record::NoRecord,
    }
}
const MACHINES: [&str; 2] = ["a", "b"];

#[derive(Debug, Clone)]
pub struct Code {
    forge: spec::Forge,
    decisions: BTreeMap<String, Option<(Step, Queue)>>,
    pushed_failed: bool,
    touched_unread: bool,
    blamed_wrongly: bool,
    cancelled_batch_run: bool,
}

impl Default for Code {
    fn default() -> Self {
        let each = |value| {
            PRS.into_iter()
                .map(|pr| (pr, value))
                .collect::<BTreeMap<_, _>>()
        };
        Self {
            forge: spec::Forge {
                history: vec![spec::Commit {
                    base: 0,
                    prs: Vec::new(),
                }],
                heads: each(0),
                labels: PRS.into_iter().map(|pr| (pr, Label::Unlabelled)).collect(),
                pr_states: PRS.into_iter().map(|pr| (pr, PrState::Open)).collect(),
                checks: PRS.into_iter().map(|pr| (pr, Checks::Pending)).collect(),
                clock: 0,
                queue: empty(),
                passed: Default::default(),
                failed: Default::default(),
                unread: Default::default(),
                runs: Default::default(),
                newest_run: 0,
                cancelled: Default::default(),
            },
            decisions: MACHINES
                .into_iter()
                .map(|machine| (machine.to_owned(), None))
                .collect(),
            pushed_failed: false,
            touched_unread: false,
            blamed_wrongly: false,
            cancelled_batch_run: false,
        }
    }
}

impl Code {
    fn decision(&mut self, picks: &Picks) -> Result<&mut Option<(Step, Queue)>> {
        let machine: String = picks.get("machine")?;
        self.decisions
            .get_mut(&machine)
            .with_context(|| format!("no machine {machine}"))
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn decide(code: &mut Code, picks: &Picks) -> Result<()> {
    let step = caller::decided(&code.forge)?;
    let pushes_failed = caller::pushes_failed(&code.forge, &step)?;
    let touches_unread = caller::touches_unread(&code.forge, &step)?;
    let blames_wrongly = caller::blames_wrongly(&code.forge, &step)?;
    let read = code.forge.queue.clone();
    let decision = code.decision(picks)?;
    if decision.is_some() {
        bail!("the machine already decided");
    }
    *decision = Some((step, read));
    code.pushed_failed |= pushes_failed;
    code.touched_unread |= touches_unread;
    code.blamed_wrongly |= blames_wrongly;
    Ok(())
}

fn act(code: &mut Code, picks: &Picks) -> Result<()> {
    let (step, read) = code
        .decision(picks)?
        .take()
        .context("the machine decided nothing")?;
    code.cancelled_batch_run |= forge::cancels_batch_run(&code.forge, &step);
    forge::apply(&mut code.forge, &step, &read)
}

fn restart(code: &mut Code, picks: &Picks) -> Result<()> {
    code.decision(picks)?
        .take()
        .context("the machine decided nothing")?;
    Ok(())
}

/// The forge refuses the step the machine decided, which changes nothing.
fn refused(code: &mut Code, picks: &Picks) -> Result<()> {
    let (step, _) = code
        .decision(picks)?
        .take()
        .context("the machine decided nothing")?;
    ensure!(step != Step::Wait, "the forge takes no step a wait names");
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let decision = |taken: &Option<(Step, Queue)>| match taken {
        None => spec::Decision::Idle,
        Some((step, read)) => spec::Decision::Decided(spec::Taken {
            step: caller::spec_step(step).expect("a decided step the spec models"),
            read: read.clone(),
        }),
    };
    Spec {
        forge: code.forge.clone(),
        decisions: (code.decisions.iter())
            .map(|(machine, taken)| (machine.clone(), decision(taken)))
            .collect(),
        pushed_failed: code.pushed_failed,
        touched_unread: code.touched_unread,
        blamed_wrongly: code.blamed_wrongly,
        cancelled_batch_run: code.cancelled_batch_run,
    }
}

#[cfg(test)]
mod tests;
