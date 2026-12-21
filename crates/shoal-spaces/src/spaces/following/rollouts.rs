use std::{fs, path::Path};

pub fn write(path: &Path, count: usize) -> u64 {
    let line = |index: usize| {
        let start = format!(
            r#"{{"type":"event_msg","payload":{{"type":"user_message","message":"{index:06}"#
        );
        format!("{start}{}\"}}}}\n", "x".repeat(1000 - start.len() - 4))
    };
    let lines: String = (0..count).map(line).collect();
    fs::write(path, &lines).unwrap();
    lines.len() as u64
}

pub fn message(event: &agent_sessions::Event) -> (u64, String) {
    match &event.kind {
        agent_sessions::EventKind::UserMessage { text } => (event.offset, text[..6].to_owned()),
        kind => panic!("{kind:?}"),
    }
}

pub fn identity(path: &Path) -> shoal_protocol::transcripts::events::FileIdentity {
    super::pages::identity(&mut fs::File::open(path).unwrap()).unwrap()
}
