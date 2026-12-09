use std::{
    collections::BTreeMap,
    fmt, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

pub const REPLAY_TRACES: &str = "SHOAL_REPLAY_TRACES";

/// What `--mbt` records in each state besides the spec's variables.
const ACTION_TAKEN: &str = "mbt::actionTaken";
const PICKS: &str = "mbt::nondetPicks";
const META: &str = "#meta";

pub type Action<C> = fn(&mut C, &Picks) -> Result<()>;

/// A step whose action has no entry fails the replay, so a new action needs its
/// decisions.
pub struct Replay<C, S> {
    start: fn() -> C,
    observe: fn(&C) -> S,
    actions: BTreeMap<&'static str, Action<C>>,
}

#[derive(Debug, Default)]
pub struct Picks(Map<String, Value>);

impl Picks {
    /// `--mbt` records a pick as an option that is empty when the step took
    /// another branch.
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        let pick = self
            .0
            .get(name)
            .with_context(|| format!("no pick `{name}`"))?;
        match pick.get("tag").and_then(Value::as_str) {
            Some("Some") => decode(pick.get("value").unwrap_or(&Value::Null)),
            _ => bail!("the step picked no value for `{name}`"),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Replayed(pub BTreeMap<&'static str, usize>);

pub fn corpus(spec: &str) -> Result<PathBuf> {
    // Read at run time: CI runs test binaries built in another checkout.
    let package = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
    Ok(Path::new(&package).join("specs/traces").join(spec))
}

struct Step {
    action: String,
    picks: Picks,
    vars: Value,
}

impl<C, S> Replay<C, S>
where
    S: DeserializeOwned + Serialize + PartialEq,
{
    pub fn new(
        start: fn() -> C,
        observe: fn(&C) -> S,
        actions: impl IntoIterator<Item = (&'static str, Action<C>)>,
    ) -> Self {
        Self {
            start,
            observe,
            actions: actions.into_iter().collect(),
        }
    }

    /// A corpus that never takes an action proves nothing of it.
    pub fn corpus(&self, dir: &Path) -> Result<Replayed> {
        let replayed = self.dir(dir)?;
        let missing: Vec<_> = (self.actions.keys())
            .filter(|action| !replayed.0.contains_key(*action))
            .copied()
            .collect();
        ensure!(
            missing.is_empty(),
            "no trace takes {}; add a seed that does with scripts/spec_traces.py",
            missing.join(", ")
        );
        Ok(replayed)
    }

    pub fn dir(&self, dir: &Path) -> Result<Replayed> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
            let path = entry?.path();
            if path.to_string_lossy().ends_with(".itf.json") {
                paths.push(path);
            }
        }
        paths.sort();
        ensure!(!paths.is_empty(), "{} holds no traces", dir.display());
        let mut replayed = Replayed::default();
        for path in paths {
            let text = fs::read_to_string(&path)?;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            replayed.add(self.trace(&name, &text)?);
        }
        Ok(replayed)
    }

    pub fn trace(&self, name: &str, text: &str) -> Result<Replayed> {
        let steps = steps(text).with_context(|| format!("cannot read the trace {name}"))?;
        let mut code = (self.start)();
        let mut replayed = Replayed::default();
        for (index, step) in steps.iter().enumerate() {
            let at = Position {
                trace: name,
                step: index,
                action: &step.action,
            };
            let Some((&action, take)) = self.actions.get_key_value(at.action) else {
                bail!("{at}: the replay has no entry for the action; map it to its decisions");
            };
            take(&mut code, &step.picks).with_context(|| format!("{at}: the code refused"))?;
            self.compare(&at, &code, step)?;
            *replayed.0.entry(action).or_default() += 1;
        }
        Ok(replayed)
    }

    fn compare(&self, at: &Position, code: &C, step: &Step) -> Result<()> {
        let spec: S = decode(&step.vars).with_context(|| format!("{at}: the spec's state"))?;
        let decided = (self.observe)(code);
        if decided == spec {
            return Ok(());
        }
        let (spec, decided) = (serde_json::to_value(spec)?, serde_json::to_value(decided)?);
        let mut differences = Vec::new();
        differ(&spec, &decided, String::new(), &mut differences);
        bail!(
            "{at} with {:?}: the code disagrees with the spec at {}\n\
             the spec's state after the step: {spec:#}\n\
             the code's state after the step: {decided:#}",
            step.picks.0,
            differences.join(", "),
        )
    }
}

impl Replayed {
    fn add(&mut self, other: Replayed) {
        for (action, steps) in other.0 {
            *self.0.entry(action).or_default() += steps;
        }
    }
}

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
    vars.remove(META);
    let action = vars.remove(ACTION_TAKEN);
    let action = action.as_ref().and_then(Value::as_str);
    let action = action.context("a state names no action; write the trace with --mbt")?;
    let picks = match vars.remove(PICKS) {
        Some(Value::Object(picks)) => picks,
        _ => bail!("a state records no picks; write the trace with --mbt"),
    };
    Ok(Step {
        action: action.to_owned(),
        picks: Picks(picks),
        vars: Value::Object(vars),
    })
}

fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    itf::from_value(value.clone()).map_err(|error| anyhow!("{error}"))
}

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
