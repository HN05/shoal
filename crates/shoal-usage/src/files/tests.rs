use std::{fs::OpenOptions, io::Write as _};

use agent_sessions::ClaudeCode;
use serde_json::{Value, json};
use shoal_protocol::transcripts::SessionFiles as Listed;

use super::*;

const MAIN: &str = "project/s1.jsonl";

fn line(record: &Value) -> String {
    format!("{record}\n")
}

fn prompt() -> String {
    line(&json!({"type": "user", "message": {"role": "user", "content": "go"}}))
}

/// The `block`th report of the response `id`, or of a response without an
/// ID; its output grows with each.
fn block(id: Option<&str>, block: u64) -> String {
    let usage = json!({"input_tokens": 5, "output_tokens": block * 10 + 1});
    let mut message = json!({
        "model": "claude-opus-5-5",
        "content": [{"type": "text", "text": "working"}],
        "usage": usage,
    });
    if let Some(id) = id {
        message["id"] = json!(id);
    }
    line(&json!({"type": "assistant", "message": message}))
}

struct Directory(tempfile::TempDir);

impl Directory {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(directory.path().join("project")).unwrap();
        Self(directory)
    }

    fn append(&self, text: &str) {
        let path = self.0.path().join(MAIN);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn found(&self) -> Found {
        Found {
            directory: self.0.path().to_owned(),
            files: Listed {
                transcript: Some(PathBuf::from(MAIN)),
                files: vec![PathBuf::from(MAIN)],
            },
        }
    }

    fn reading(&self, recorded: BTreeMap<PathBuf, u64>) -> SessionFiles {
        let parser = Session::new(ClaudeCode::default());
        SessionFiles::new(parser, PathBuf::from(MAIN), recorded)
    }
}

/// Each response's ID, turn and output.
fn told(responses: &[Response]) -> Vec<(Option<String>, Option<u32>, u64)> {
    (responses.iter())
        .map(|response| {
            (
                response.usage.response.clone(),
                response.turn,
                response.usage.output,
            )
        })
        .collect()
}

#[test]
fn a_turn_counts_each_response_once_at_its_last_report() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1) + &block(Some("m1"), 2)));
    let mut counted = Counted::default();
    let advanced =
        directory
            .reading(BTreeMap::new())
            .advance(&directory.found(), Step::Read, &mut counted)?;
    assert_eq!(told(&advanced.responses), []);
    let reading = advanced.reading.expect("a read keeps the reading");
    directory.append(&(block(Some("m1"), 3) + &block(Some("m2"), 1)));
    let advanced = reading.advance(&directory.found(), Step::Settle, &mut counted)?;
    assert_eq!(
        told(&advanced.responses),
        [
            (Some("m1".into()), Some(1), 31),
            (Some("m2".into()), Some(1), 11)
        ]
    );
    Ok(())
}

#[test]
fn a_reading_ends_where_the_whole_records_it_read_end() -> Result<()> {
    let directory = Directory::new();
    let whole = prompt() + &block(Some("m1"), 1);
    directory.append(&(whole.clone() + "{\"type\":"));
    let advanced = directory.reading(BTreeMap::new()).advance(
        &directory.found(),
        Step::Finish,
        &mut Counted::default(),
    )?;
    let expected = BTreeMap::from([(PathBuf::from(MAIN), whole.len() as u64)]);
    assert_eq!(advanced.ends, expected);
    assert!(advanced.reading.is_none(), "a finished reading is kept");
    Ok(())
}

#[test]
fn a_reading_after_a_restart_counts_nothing_an_earlier_one_counted() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1) + &block(None, 1)));
    let mut counted = Counted::default();
    let first = directory.reading(BTreeMap::new()).advance(
        &directory.found(),
        Step::Settle,
        &mut counted,
    )?;
    assert_eq!(told(&first.responses).len(), 2);
    directory.append(&(prompt() + &block(None, 2)));
    let again =
        directory
            .reading(first.ends)
            .advance(&directory.found(), Step::Settle, &mut counted)?;
    assert_eq!(told(&again.responses), [(None, Some(2), 21)]);
    Ok(())
}

#[test]
fn a_file_written_anew_is_read_from_its_start() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1) + &prompt()));
    let mut counted = Counted::default();
    let first = directory.reading(BTreeMap::new()).advance(
        &directory.found(),
        Step::Settle,
        &mut counted,
    )?;
    std::fs::write(
        directory.0.path().join(MAIN),
        prompt() + &block(Some("m2"), 1),
    )?;
    let reading = first.reading.expect("a settled reading is kept");
    let again = reading.advance(&directory.found(), Step::Settle, &mut counted)?;
    let responses: Vec<_> = (again.responses.iter())
        .map(|response| response.usage.response.clone())
        .collect();
    assert_eq!(responses, [Some("m2".to_owned())]);
    Ok(())
}
