//! Replays the traces of a Quint spec, which `quint run --mbt --out-itf`
//! writes, against the decisions the spec's actions stand for, as
//! `docs/design/states.md#replay` says.
use std::{
    collections::BTreeMap,
    fmt::{self, Debug},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

/// The variable that names a directory of traces for a spec's fresh-trace
/// test, which CI's fresh-trace job runs, to replay instead of its corpus.
pub const REPLAY_TRACES: &str = "SHOAL_REPLAY_TRACES";

/// What `--mbt` records in each state besides the spec's variables.
const ACTION_TAKEN: &str = "mbt::actionTaken";
const PICKS: &str = "mbt::nondetPicks";

/// Given the spec's state before a step and the step's picks, the state
/// after it.
pub type Decision<S, P> = Box<dyn Fn(&S, &P) -> Result<S>>;

/// How a replay treats a step that takes an action of the spec.
pub enum Action<S, P> {
    /// The decision the action stands for. Given the spec's state before the
    /// step and the step's picks, it maps that state to the decision's
    /// inputs, decides, and maps the outcome back to the spec's state after
    /// the step. An error, such as the decision's refusal, fails the replay.
    Decided(Decision<S, P>),
    /// The action's decision is not a pure function yet: the step takes the
    /// trace's next state as it is.
    Pending,
}

impl<S, P> Action<S, P> {
    pub fn decided(decide: impl Fn(&S, &P) -> Result<S> + 'static) -> Self {
        Self::Decided(Box::new(decide))
    }
}

/// A spec's actions, by the names `--mbt` records. A step whose action has
/// no entry fails the replay, so a new action needs its decision.
pub struct Replay<S, P> {
    actions: BTreeMap<&'static str, Action<S, P>>,
}

/// How many steps each decided action replayed.
#[derive(Debug, Default, PartialEq)]
pub struct Replayed {
    pub decided: BTreeMap<&'static str, usize>,
}

/// A value Quint picked for a step with `nondet`, which `--mbt` records as
/// an option.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Pick<T> {
    Some(T),
    None,
}

impl<T> Pick<T> {
    pub fn get(&self) -> Result<&T> {
        match self {
            Self::Some(value) => Ok(value),
            Self::None => bail!("the step picked no value"),
        }
    }
}

/// The corpus of `spec` in the testing package: the traces
/// `scripts/spec_traces.py` writes beside the spec.
pub fn corpus(spec: &str) -> Result<PathBuf> {
    // Read at run time: a test binary a workspace keeps from its seed build
    // was compiled in the seed's checkout.
    let package = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
    Ok(Path::new(&package).join("specs/traces").join(spec))
}

/// A step of a trace: the action it took, what it picked, and the spec's
/// variables after it, all as ITF.
struct Step {
    action: String,
    picks: Value,
    vars: Value,
}

impl<S, P> Replay<S, P>
where
    S: DeserializeOwned + Serialize + PartialEq,
    P: DeserializeOwned + Debug,
{
    pub fn new(actions: impl IntoIterator<Item = (&'static str, Action<S, P>)>) -> Self {
        Self {
            actions: actions.into_iter().collect(),
        }
    }

    /// Replays every `.itf.json` trace in `dir`, in the order of their names.
    pub fn dir(&self, dir: &Path) -> Result<Replayed> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
            let path = entry?.path();
            if path.to_string_lossy().ends_with(".itf.json") {
                paths.push(path);
            }
        }
        paths.sort();
        anyhow::ensure!(!paths.is_empty(), "{} holds no traces", dir.display());
        let mut replayed = Replayed::default();
        for path in paths {
            let text = fs::read_to_string(&path)?;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            replayed.add(self.trace(&name, &text)?);
        }
        Ok(replayed)
    }

    /// Replays the trace `text`, which `name` names in a failure.
    pub fn trace(&self, name: &str, text: &str) -> Result<Replayed> {
        let steps = steps(text).with_context(|| format!("cannot read the trace {name}"))?;
        let mut replayed = Replayed::default();
        for (index, pair) in steps.windows(2).enumerate() {
            let at = Position {
                trace: name,
                step: index + 1,
                action: &pair[1].action,
            };
            let Some((&action, entry)) = self.actions.get_key_value(at.action) else {
                bail!("{at}: the replay has no entry for the action; map it to its decision");
            };
            if let Action::Decided(decide) = entry {
                self.step(&at, decide.as_ref(), &pair[0], &pair[1])?;
                *replayed.decided.entry(action).or_default() += 1;
            }
        }
        Ok(replayed)
    }

    /// Decides `after`'s action over `before`'s state and compares the
    /// outcome with `after`'s state.
    fn step(
        &self,
        at: &Position,
        decide: &dyn Fn(&S, &P) -> Result<S>,
        before: &Step,
        after: &Step,
    ) -> Result<()> {
        let state: S = decode(&before.vars).with_context(|| format!("{at}: the state before"))?;
        let picks: P = decode(&after.picks).with_context(|| format!("{at}: the picks"))?;
        let spec: S = decode(&after.vars).with_context(|| format!("{at}: the state after"))?;
        let decided = decide(&state, &picks)
            .with_context(|| format!("{at} with {picks:?}: the decision failed"))?;
        if decided == spec {
            return Ok(());
        }
        let (spec, decided) = (
            serde_json::to_value(&spec)?,
            serde_json::to_value(&decided)?,
        );
        let mut differences = Vec::new();
        differ(&spec, &decided, String::new(), &mut differences);
        bail!(
            "{at} with {picks:?}: the decision disagrees with the spec at {}\n\
             the spec's state after the step: {spec:#}\n\
             the decision's state after the step: {decided:#}",
            differences.join(", "),
        )
    }
}

impl Replayed {
    fn add(&mut self, other: Replayed) {
        for (action, steps) in other.decided {
            *self.decided.entry(action).or_default() += steps;
        }
    }

    /// Fails unless every decided action of `replay` replayed a step: a
    /// corpus that never takes an action proves nothing about its decision.
    pub fn covers<S, P>(&self, replay: &Replay<S, P>) -> Result<()> {
        let missing: Vec<_> = (replay.actions.iter())
            .filter(|(action, entry)| {
                matches!(entry, Action::Decided(_)) && !self.decided.contains_key(*action)
            })
            .map(|(action, _)| *action)
            .collect();
        anyhow::ensure!(
            missing.is_empty(),
            "no trace takes {}; add a seed that does with scripts/spec_traces.py",
            missing.join(", ")
        );
        Ok(())
    }
}

/// Where a step is, for its failure.
struct Position<'a> {
    trace: &'a str,
    step: usize,
    action: &'a str,
}

impl fmt::Display for Position<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            trace,
            step,
            action,
        } = self;
        write!(f, "trace {trace}, step {step}, action `{action}`")
    }
}

fn steps(text: &str) -> Result<Vec<Step>> {
    let trace: Value = serde_json::from_str(text)?;
    let states = trace.get("states").and_then(Value::as_array);
    let states = states.context("the trace has no states")?;
    states.iter().map(step).collect()
}

fn step(state: &Value) -> Result<Step> {
    let mut vars = state.as_object().context("a state is no record")?.clone();
    vars.remove("#meta");
    let action = vars.remove(ACTION_TAKEN);
    let action = action.as_ref().and_then(Value::as_str);
    let action = action.context("a state names no action; write the trace with --mbt")?;
    Ok(Step {
        action: action.to_owned(),
        picks: vars.remove(PICKS).context("a state has no picks")?,
        vars: Value::Object(vars),
    })
}

fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    itf::from_value(value.clone()).map_err(|error| anyhow!("{error}"))
}

/// The paths at which `spec` and `decided` differ.
fn differ(spec: &Value, decided: &Value, path: String, differences: &mut Vec<String>) {
    match (spec, decided) {
        (Value::Object(spec), Value::Object(decided)) => {
            let added = decided.keys().filter(|key| !spec.contains_key(*key));
            for key in spec.keys().chain(added) {
                let (left, right) = (spec.get(key), decided.get(key));
                let (left, right) = (left.unwrap_or(&Value::Null), right.unwrap_or(&Value::Null));
                differ(left, right, format!("{path}.{key}"), differences);
            }
        }
        _ if spec != decided => differences.push(path),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
