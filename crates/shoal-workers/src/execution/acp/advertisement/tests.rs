use super::*;

fn initialize(session_capabilities: &str) -> String {
    format!(
        r#"{{"method":"initialize","result":{{"protocolVersion":1,"agentCapabilities":{{"sessionCapabilities":{session_capabilities}}}}}}}"#
    )
}

#[test]
fn last_initialize_answer_tells_what_the_agent_advertised() {
    let lines = [
        initialize(r#"{"fork":{}}"#),
        r#"{"method":"session/prompt","params":{"sessionId":"s1","prompt":[]}}"#.to_owned(),
        initialize(r#"{"resume":{}}"#),
    ]
    .join("\n");
    let advertised = last_advertisement(&lines);
    assert!(
        advertised.is_some_and(|advertised| advertised.resume && !advertised.fork),
        "{advertised:?}"
    );
}

#[test]
fn file_without_an_initialize_answer_records_nothing() {
    let lines = r#"{"method":"session/prompt","params":{"sessionId":"s1","prompt":[]}}"#;
    assert_eq!(last_advertisement(lines), None);
}

#[test]
fn lookup_finds_the_session_file_in_any_spaces_directory() {
    let root = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let paths = Paths::for_test(root.path());
    let directory = paths.acp_sessions(&"space-2".into());
    std::fs::create_dir_all(&directory).unwrap_or_else(|error| panic!("{error}"));
    let file = session_file::path(&directory, "s1");
    std::fs::write(file, initialize(r#"{"fork":{}}"#)).unwrap_or_else(|error| panic!("{error}"));
    let advertised = recorded_advertisement(&paths, &"s1".into());
    assert!(
        advertised.is_some_and(|advertised| advertised.fork),
        "{advertised:?}"
    );
    assert_eq!(recorded_advertisement(&paths, &"s2".into()), None);
}
