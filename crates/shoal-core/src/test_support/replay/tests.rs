use serde_json::json;

use super::*;

/// A counter spec's state: `n`, which `add` raises by its pick and `log`
/// leaves alone.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Counter {
    n: i64,
}

#[derive(Debug, Deserialize)]
struct Picks {
    by: Pick<i64>,
}

fn add(state: &Counter, picks: &Picks) -> Result<Counter> {
    Ok(Counter {
        n: state.n + picks.by.get()?,
    })
}

fn add_twice(state: &Counter, picks: &Picks) -> Result<Counter> {
    Ok(Counter {
        n: state.n + 2 * picks.by.get()?,
    })
}

fn refuse(_: &Counter, _: &Picks) -> Result<Counter> {
    bail!("refused")
}

/// A state as `--mbt` writes it, with `n` as an ITF big integer.
fn state(action: &str, by: i64, n: i64) -> Value {
    json!({
        "#meta": {"index": 0},
        "mbt::actionTaken": action,
        "mbt::nondetPicks": {"by": {"tag": "Some", "value": {"#bigint": by.to_string()}}},
        "n": {"#bigint": n.to_string()},
    })
}

fn trace(states: Vec<Value>) -> String {
    json!({"#meta": {"format": "ITF"}, "vars": ["n"], "states": states}).to_string()
}

/// `add` by 2, `log`, `add` by 3.
fn counted() -> String {
    trace(vec![
        state("init", 0, 0),
        state("add", 2, 2),
        state("log", 5, 2),
        state("add", 3, 5),
    ])
}

fn replay(add: fn(&Counter, &Picks) -> Result<Counter>) -> Replay<Counter, Picks> {
    Replay::new([("add", Action::decided(add)), ("log", Action::Pending)])
}

#[test]
fn a_trace_whose_decisions_agree_replays_each_decided_step() {
    let replayed = replay(add).trace("counted", &counted()).unwrap();

    assert_eq!(replayed.decided, BTreeMap::from([("add", 2)]));
}

#[test]
fn a_decision_that_disagrees_names_the_step_and_where_the_states_differ() {
    let error = replay(add_twice).trace("counted", &counted()).unwrap_err();

    let message = format!("{error:#}");
    assert!(
        message.contains("trace counted, step 1, action `add`") && message.contains("at .n"),
        "{message}"
    );
}

#[test]
fn a_refusal_where_the_spec_takes_the_action_fails() {
    let error = replay(refuse).trace("counted", &counted()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("step 1, action `add`"), "{message}");
}

#[test]
fn an_action_without_an_entry_fails() {
    let replay = Replay::new([("add", Action::decided(add))]);

    let error = replay.trace("counted", &counted()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("step 2, action `log`"), "{message}");
}

#[test]
fn a_trace_without_the_actions_taken_is_refused() {
    let text = json!({"states": [{"#meta": {}, "n": {"#bigint": "0"}}]}).to_string();

    replay(add).trace("plain", &text).unwrap_err();
}

#[test]
fn a_corpus_that_never_takes_a_decided_action_does_not_cover_it() {
    let replay = Replay::new([("add", Action::decided(add)), ("log", Action::decided(add))]);
    let only_adds = trace(vec![state("init", 0, 0), state("add", 2, 2)]);

    let replayed = replay.trace("adds", &only_adds).unwrap();

    let error = replayed.covers(&replay).unwrap_err();
    assert!(error.to_string().contains("no trace takes log"), "{error}");
}

#[test]
fn a_directory_replays_its_traces_together() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.itf.json"), counted()).unwrap();
    fs::write(dir.path().join("b.itf.json"), counted()).unwrap();
    fs::write(dir.path().join("notes.txt"), "not a trace").unwrap();

    let replayed = replay(add).dir(dir.path()).unwrap();

    assert_eq!(replayed.decided, BTreeMap::from([("add", 4)]));
}
