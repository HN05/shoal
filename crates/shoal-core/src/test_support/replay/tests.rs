use serde::Deserialize;
use serde_json::json;

use super::*;

/// A counter spec's state: `n`, which `add` raises by its pick and `log`
/// leaves alone.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Counter {
    n: i64,
}

fn start() -> i64 {
    -1
}

fn observe(n: &i64) -> Counter {
    Counter { n: *n }
}

fn init(n: &mut i64, _: &Picks) -> Result<()> {
    *n = 0;
    Ok(())
}

fn add(n: &mut i64, picks: &Picks) -> Result<()> {
    *n += picks.get::<i64>("by")?;
    Ok(())
}

fn add_twice(n: &mut i64, picks: &Picks) -> Result<()> {
    *n += 2 * picks.get::<i64>("by")?;
    Ok(())
}

fn log(_: &mut i64, _: &Picks) -> Result<()> {
    Ok(())
}

fn refuse(_: &mut i64, _: &Picks) -> Result<()> {
    bail!("refused")
}

/// A state as `--mbt` writes it, with `n` as an ITF big integer.
fn state(action: &str, by: Option<i64>, n: i64) -> Value {
    let by = match by {
        Some(by) => json!({"tag": "Some", "value": {"#bigint": by.to_string()}}),
        None => json!({"tag": "None", "value": {"#tup": []}}),
    };
    json!({
        "#meta": {"index": 0},
        "mbt::actionTaken": action,
        "mbt::nondetPicks": {"by": by},
        "n": {"#bigint": n.to_string()},
    })
}

fn trace(states: Vec<Value>) -> String {
    json!({"#meta": {"format": "ITF"}, "vars": ["n"], "states": states}).to_string()
}

/// `init`, `add` by 2, `log`, `add` by 3.
fn counted() -> String {
    trace(vec![
        state("init", None, 0),
        state("add", Some(2), 2),
        state("log", None, 2),
        state("add", Some(3), 5),
    ])
}

fn replay(add: Action<i64>) -> Replay<i64, Counter> {
    Replay::new(
        start,
        observe,
        [("init", init as Action<i64>), ("add", add), ("log", log)],
    )
}

#[test]
fn a_trace_the_code_agrees_with_replays_each_step() {
    let replayed = replay(add).trace("counted", &counted()).unwrap();

    let steps = BTreeMap::from([("init", 1), ("add", 2), ("log", 1)]);
    assert_eq!(replayed, Replayed(steps));
}

#[test]
fn a_decision_that_disagrees_names_the_step_and_where_the_states_differ() {
    let error = replay(add_twice).trace("counted", &counted()).unwrap_err();

    let message = format!("{error:#}");
    let names = "trace counted, step 1, action `add`";
    assert!(message.contains(names), "{message}");
    assert!(
        message.contains("disagrees with the spec at .n"),
        "{message}"
    );
}

#[test]
fn an_action_without_an_entry_fails_the_replay() {
    let replay = Replay::new(
        start,
        observe,
        [("init", init as Action<i64>), ("add", add)],
    );

    let error = replay.trace("counted", &counted()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("step 2, action `log`"), "{message}");
    assert!(message.contains("no entry for the action"), "{message}");
}

#[test]
fn a_decision_that_refuses_the_step_fails_the_replay() {
    let error = replay(refuse).trace("counted", &counted()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("step 1, action `add`"), "{message}");
    assert!(message.contains("refused"), "{message}");
}

#[test]
fn a_step_that_picked_nothing_has_no_value() {
    let skipped = trace(vec![state("init", None, 0), state("add", None, 0)]);

    let error = replay(add).trace("skipped", &skipped).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("picked no value for `by`"), "{message}");
}

#[test]
fn a_trace_without_mbt_metadata_is_refused() {
    let plain = json!({"states": [{"#meta": {"index": 0}, "n": {"#bigint": "0"}}]});

    let error = replay(add).trace("plain", &plain.to_string()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("--mbt"), "{message}");
}

#[test]
fn a_corpus_that_never_takes_an_action_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-1.itf.json");
    let without_log = trace(vec![state("init", None, 0), state("add", Some(2), 2)]);
    fs::write(&path, without_log).unwrap();

    let error = replay(add).corpus(dir.path()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("no trace takes log"), "{message}");
}

#[test]
fn a_corpus_replays_each_trace_of_its_directory() {
    let dir = tempfile::tempdir().unwrap();
    for seed in [1, 2] {
        fs::write(dir.path().join(format!("seed-{seed}.itf.json")), counted()).unwrap();
    }
    fs::write(dir.path().join("notes.txt"), "not a trace").unwrap();

    let replayed = replay(add).corpus(dir.path()).unwrap();

    let steps = BTreeMap::from([("init", 2), ("add", 4), ("log", 2)]);
    assert_eq!(replayed, Replayed(steps));
}
