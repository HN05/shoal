use agent_sessions::{ClaudeCode, Session};
use proptest::{collection::vec, prelude::*};
use serde_json::{Value, json};
use shoal_core::test_support::properties::config;

use super::*;

/// A response: how many content blocks report its usage, and the blocks of
/// each response of the subagent its last block starts, if it starts one.
#[derive(Debug, Clone)]
struct Planned {
    blocks: u64,
    subagent: Option<Vec<u64>>,
}

/// A session's files, with the line of each response it counts.
struct Written {
    main: PathBuf,
    files: Vec<(PathBuf, Vec<u8>)>,
    counted: Vec<String>,
}

fn planned() -> impl Strategy<Value = Planned> {
    let subagent = prop::option::of(vec(1u64..=2, 1..3));
    (1u64..=3, subagent).prop_map(|(blocks, subagent)| Planned { blocks, subagent })
}

fn turns() -> impl Strategy<Value = Vec<Vec<Planned>>> {
    vec(vec(planned(), 0..4), 1..4)
}

/// Which file each read takes bytes of, among those with bytes left, and
/// how many.
fn steps() -> impl Strategy<Value = Vec<(usize, usize)>> {
    vec((any::<usize>(), 1usize..300), 0..80)
}

fn line(record: &Value) -> Vec<u8> {
    format!("{record}\n").into_bytes()
}

fn prompt() -> Vec<u8> {
    line(&json!({"type": "user", "message": {"role": "user", "content": "go"}}))
}

/// The `block`th report of the response `id`, whose output grows with each.
fn block(id: &str, block: u64, content: Value) -> Vec<u8> {
    let usage = json!({
        "input_tokens": 5,
        "cache_read_input_tokens": 100,
        "cache_creation_input_tokens": 10,
        "output_tokens": block * 10 + 1,
    });
    let message =
        json!({"id": id, "model": "claude-opus-5-5", "content": [content], "usage": usage});
    line(&json!({"type": "assistant", "message": message}))
}

/// The lines of the response `id` with `blocks` reports, the last of which
/// makes `call` where it starts a subagent.
fn response(id: &str, blocks: u64, call: Option<&str>) -> Vec<u8> {
    (1..=blocks)
        .flat_map(|number| {
            let content = match call {
                Some(call) if number == blocks => {
                    json!({"type": "tool_use", "id": call, "name": "Agent", "input": {}})
                }
                _ => json!({"type": "text", "text": "working"}),
            };
            block(id, number, content)
        })
        .collect()
}

fn started(call: &str, subagent: &str) -> Vec<u8> {
    let result = json!({"type": "tool_result", "tool_use_id": call, "content": "started"});
    line(&json!({
        "type": "user",
        "message": {"role": "user", "content": [result]},
        "toolUseResult": {"agentId": subagent, "description": "look"},
    }))
}

fn counted(agent: &str, turn: u32, id: &str, blocks: u64) -> String {
    format!(
        "{agent} turn Some({turn}): Some({id:?}) out {}",
        blocks * 10 + 1
    )
}

/// The files of a session named `name` whose main file starts with
/// `copied`, the lines a fork copied from its parent, which held `before`
/// prompts, and goes on with `turns`.
fn write(name: &str, copied: &[u8], before: u32, turns: &[Vec<Planned>]) -> Written {
    let main = PathBuf::from(format!("{name}.jsonl"));
    let mut bytes = copied.to_vec();
    let mut files = Vec::new();
    let mut lines = Vec::new();
    for (index, responses) in turns.iter().enumerate() {
        let turn = before + u32::try_from(index).unwrap_or(u32::MAX) + 1;
        bytes.extend(prompt());
        for (number, planned) in responses.iter().enumerate() {
            let id = format!("{name}-{turn}-{number}");
            let call = format!("call-{id}");
            let calls = planned.subagent.as_ref().map(|_| call.as_str());
            bytes.extend(response(&id, planned.blocks, calls));
            lines.push(counted("Main", turn, &id, planned.blocks));
            let Some(subagent) = &planned.subagent else {
                continue;
            };
            let agent = format!("agent{id}");
            bytes.extend(started(&call, &agent));
            let mut transcript = prompt();
            for (position, blocks) in subagent.iter().enumerate() {
                let id = format!("{agent}-{position}");
                transcript.extend(response(&id, *blocks, None));
                let named = format!("Subagent {{ id: Some({agent:?}) }}");
                lines.push(counted(&named, turn, &id, *blocks));
            }
            let file = PathBuf::from(format!("{name}/subagents/agent-{agent}.jsonl"));
            files.push((file, transcript));
        }
    }
    files.insert(0, (main.clone(), bytes));
    lines.sort();
    Written {
        main,
        files,
        counted: lines,
    }
}

/// A reading of a session's files as their bytes arrive.
struct Feed<'a> {
    written: &'a Written,
    session: Session,
    reading: Reading,
    read: Vec<usize>,
    responses: Vec<Response>,
}

impl<'a> Feed<'a> {
    fn new(written: &'a Written) -> Self {
        Self {
            written,
            session: Session::new(ClaudeCode::default()),
            reading: Reading::new(written.main.clone()),
            read: vec![0; written.files.len()],
            responses: Vec::new(),
        }
    }

    /// The files with bytes left to read.
    fn left(&self) -> Vec<usize> {
        (0..self.written.files.len())
            .filter(|&file| self.read[file] < self.written.files[file].1.len())
            .collect()
    }

    /// Read up to `length` more bytes of `file`.
    fn take(&mut self, file: usize, length: usize, counted: &mut Counted) {
        let (path, bytes) = &self.written.files[file];
        let start = self.read[file];
        let end = start.saturating_add(length).min(bytes.len());
        let offset = u64::try_from(start).unwrap_or(u64::MAX);
        let events = self.session.read(path, offset, &bytes[start..end]);
        self.responses.extend(self.reading.read(&events, counted));
        self.read[file] = end;
    }
}

/// The sorted lines of the responses of `written` that `counted` did not
/// count, read in `steps`, then each file's rest in order.
fn read_in(written: &Written, steps: &[(usize, usize)], counted: &mut Counted) -> Vec<String> {
    let mut feed = Feed::new(written);
    for &(choice, length) in steps {
        let left = feed.left();
        if left.is_empty() {
            break;
        }
        feed.take(left[choice % left.len()], length, counted);
    }
    for file in 0..written.files.len() {
        feed.take(file, usize::MAX, counted);
    }
    let mut responses = feed.responses;
    responses.extend(feed.reading.finish(counted));
    let mut lines = lines(&responses);
    lines.sort();
    lines
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn records_do_not_depend_on_how_the_bytes_are_split_into_reads(
        turns in turns(),
        steps in steps(),
    ) {
        let written = write("s", &[], 0, &turns);
        let whole = read_in(&written, &[], &mut Counted::default());
        prop_assert_eq!(&whole, &written.counted);
        let split = read_in(&written, &steps, &mut Counted::default());
        prop_assert_eq!(split, whole);
    }

    #[test]
    fn a_forks_copied_records_count_once(
        parent in turns(),
        own in turns(),
        steps in steps(),
    ) {
        let mut counted = Counted::default();
        let parent = write("p", &[], 0, &parent);
        let fork = write("f", &parent.files[0].1, before(&parent), &own);
        let mut read = read_in(&parent, &steps, &mut counted);
        read.extend(read_in(&fork, &steps, &mut counted));
        read.sort();
        let mut each_once = parent.counted.clone();
        each_once.extend(fork.counted.iter().cloned());
        each_once.sort();
        prop_assert_eq!(read, each_once);
    }
}

/// The prompts `written`'s main file holds.
fn before(written: &Written) -> u32 {
    let prompt = prompt();
    let main = &written.files[0].1;
    let prompts = main
        .windows(prompt.len())
        .filter(|window| *window == prompt);
    u32::try_from(prompts.count()).unwrap_or(u32::MAX)
}
