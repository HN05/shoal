use std::{collections::BTreeMap, fs, path::PathBuf};

use super::*;
use crate::transcripts::{acp, claude::Claude, codex::Codex};

fn write(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "x").unwrap();
}

fn paths(files: &[&str]) -> Vec<PathBuf> {
    files.iter().map(PathBuf::from).collect()
}

/// An environment that inherits none of the user's own variables, such as
/// a `CODEX_HOME` that would point the lookup at their sessions.
fn isolated(home: &Path) -> AgentEnvironment<'_> {
    AgentEnvironment::inherited(home, Box::leak(Box::default()))
}

fn locate(home: &Path, sessions: &SpaceSessions) -> Vec<Transcript> {
    let environments = Environments::recorded(home, &sessions.environments);
    locate_in(&environments, sessions)
}

#[test]
fn claude_sessions_are_the_transcript_and_its_directory_in_any_project() {
    let home = tempfile::tempdir().unwrap();
    let environment = isolated(home.path());
    let directory = Claude.session_dir(&environment).unwrap();
    assert_eq!(directory, home.path().join(".claude/projects"));
    assert_eq!(
        Claude.session_files(&directory, "s1").unwrap(),
        SessionFiles::default()
    );
    write(&directory.join("-a/s1.jsonl"));
    write(&directory.join("-a/s1/subagents/one.jsonl"));
    write(&directory.join("-a/s2.jsonl"));
    write(&directory.join("-b/s1/tool-results/big.txt"));
    assert_eq!(
        Claude.session_files(&directory, "s1").unwrap(),
        SessionFiles {
            transcript: Some("-a/s1.jsonl".into()),
            files: paths(&[
                "-a/s1.jsonl",
                "-a/s1/subagents/one.jsonl",
                "-b/s1/tool-results/big.txt"
            ]),
        }
    );

    let configured = BTreeMap::from([(
        crate::env::CLAUDE_CONFIG_DIR.to_owned(),
        home.path().join("claude").into_os_string(),
    )]);
    let environment = AgentEnvironment {
        configured: &configured,
        ..isolated(home.path())
    };
    assert_eq!(
        Claude.session_dir(&environment).unwrap(),
        home.path().join("claude/projects")
    );
}

#[test]
fn codex_sessions_are_the_rollout_named_after_them() {
    let home = tempfile::tempdir().unwrap();
    let environment = isolated(home.path());
    let directory = Codex.session_dir(&environment).unwrap();
    assert_eq!(directory, home.path().join(".codex/sessions"));
    write(&directory.join("2026/10/30/rollout-2026-10-30T01-02-03-s1.jsonl"));
    write(&directory.join("2026/10/30/rollout-2026-10-30T01-02-03-xs1.jsonl"));
    write(&directory.join("2026/10/29/rollout-2026-10-29T01-02-03-s2.jsonl"));
    let rollout = PathBuf::from("2026/10/30/rollout-2026-10-30T01-02-03-s1.jsonl");
    assert_eq!(
        Codex.session_files(&directory, "s1").unwrap(),
        SessionFiles {
            transcript: Some(rollout.clone()),
            files: vec![rollout],
        }
    );
}

#[test]
fn an_inherited_tool_directory_counts_unless_configured() {
    let home = tempfile::tempdir().unwrap();
    let mut environment = isolated(home.path());
    let inherited = Environment::from_iter([(crate::env::CODEX_HOME, "/codex")]);
    environment.inherited = &inherited;
    assert_eq!(
        Codex.session_dir(&environment).unwrap(),
        Path::new("/codex/sessions")
    );
    let configured = BTreeMap::from([(
        crate::env::CODEX_HOME.to_owned(),
        home.path().join("codex").into_os_string(),
    )]);
    environment.configured = &configured;
    assert_eq!(
        Codex.session_dir(&environment).unwrap(),
        home.path().join("codex/sessions")
    );
}

#[test]
fn an_agents_config_variables_include_inherited_ones() {
    let home = tempfile::tempdir().unwrap();
    let mut environment = isolated(home.path());
    let inherited = Environment::from_iter([(crate::env::CLAUDE_CONFIG_DIR, "/inherited")]);
    environment.inherited = &inherited;
    let configured = BTreeMap::from([
        (crate::env::CODEX_HOME.to_owned(), "/codex".into()),
        ("OTHER".to_owned(), "/other".into()),
    ]);
    environment.configured = &configured;
    assert_eq!(
        environment.config_variables(),
        BTreeMap::from([
            (
                crate::env::CLAUDE_CONFIG_DIR.to_owned(),
                "/inherited".into()
            ),
            (crate::env::CODEX_HOME.to_owned(), "/codex".into()),
        ])
    );
}

#[test]
fn only_this_process_environment_inherits() {
    let home = tempfile::tempdir().unwrap();
    let inherited = Environment::from_iter([(crate::env::CODEX_HOME, "/inherited")]);
    let environments = Environments::new(home.path(), &[BTreeMap::new()], &inherited);
    let read = environments
        .each()
        .iter()
        .map(|environment| environment.variable(crate::env::CODEX_HOME))
        .collect::<Vec<_>>();
    assert_eq!(read, [Some("/inherited".into()), None]);
}

#[test]
fn a_session_is_found_in_the_first_environment_that_has_it() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = home.path().join("elsewhere");
    let environments = Environments::recorded(
        home.path(),
        &[BTreeMap::from([(
            crate::env::CODEX_HOME.to_owned(),
            elsewhere.display().to_string(),
        )])],
    );
    let environments = environments.each();
    let found = |id| find(&Codex, &environments, id).unwrap();
    assert_eq!(found("s1"), None);
    write(&elsewhere.join("sessions/2026/10/30/rollout-1-s1.jsonl"));
    let found = found("s1").unwrap();
    assert_eq!(found.directory, elsewhere.join("sessions"));
    assert_eq!(
        found.files.transcript,
        Some("2026/10/30/rollout-1-s1.jsonl".into())
    );
}

#[test]
fn an_acp_session_is_found_only_among_the_sessions_of_its_space() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(home.path());
    let space = SpaceId::from("space-a");
    let environments = Environments::of_space((&paths, &space), &[], &Environment::default());
    let environments = environments.each();
    let found = |id| find(&acp::Acp, &environments, id).unwrap();
    write(&paths.state.join("acp-sessions/space-b/ses_1.jsonl"));
    assert_eq!(found("ses_1"), None);
    write(&paths.state.join("acp-sessions/space-a/ses_1.jsonl"));
    let found = found("ses_1").unwrap();
    assert_eq!(found.directory, paths.state.join("acp-sessions/space-a"));
    assert_eq!(found.files.files, [PathBuf::from("ses_1.jsonl")]);
}

#[test]
fn a_lookup_for_no_space_finds_no_acp_session() {
    let home = tempfile::tempdir().unwrap();
    let environments = Environments::recorded(home.path(), &[]);

    let found = find(&acp::Acp, &environments.each(), "ses_1");

    assert!(found.is_err(), "{found:?}");
}

#[test]
fn session_ids_name_one_file() {
    assert!(is_file_name("0f0e-11"));
    for id in ["", "..", "a/b", "/abs", "."] {
        assert!(!is_file_name(id), "{id}");
    }
}

fn reported(agent: &str, session: &str, execution: Option<&str>) -> ReportedSession {
    ReportedSession {
        agent: agent.into(),
        session: session.into(),
        execution: execution.map(Into::into),
        current: execution.is_none(),
        continued_from: None,
    }
}

#[test]
fn each_session_comes_with_the_files_this_machine_has() {
    let home = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude/projects/-work");
    write(&claude.join("s1.jsonl"));
    write(&claude.join("s1/subagents/one.jsonl"));
    let rollout = home
        .path()
        .join(".codex/sessions/2026/10/30/rollout-2026-10-30T01-02-03-s2.jsonl");
    write(&rollout);
    let sessions = SpaceSessions {
        sessions: vec![
            reported("claude", "s1", Some("e1")),
            reported("codex", "s2", Some("e2")),
            reported("claude", "gone", Some("e3")),
            reported("custom", "s4", Some("e4")),
            reported("claude", "s1", None),
        ],
        integrations: BTreeMap::from([
            ("claude".into(), IntegrationKind::Claude),
            ("codex".into(), IntegrationKind::Codex),
            ("custom".into(), IntegrationKind::None),
        ]),
        environments: Vec::new(),
    };
    let transcripts = locate(home.path(), &sessions);
    let found: Vec<_> = transcripts
        .iter()
        .map(|transcript| (transcript.path.clone(), transcript.files.clone()))
        .collect();
    let transcript = claude.join("s1.jsonl");
    let claude_files = vec![transcript.clone(), claude.join("s1/subagents/one.jsonl")];
    assert_eq!(
        found,
        [
            (Some(transcript.clone()), claude_files.clone()),
            (Some(rollout.clone()), vec![rollout]),
            (None, Vec::new()),
            (None, Vec::new()),
            (Some(transcript), claude_files),
        ]
    );
    let reported: Vec<_> = transcripts
        .into_iter()
        .map(|transcript| {
            assert_eq!(transcript.error, None);
            transcript.session
        })
        .collect();
    assert_eq!(reported, sessions.sessions);
}

#[test]
fn a_transcript_is_had_only_where_its_tool_kept_it() {
    let home = tempfile::tempdir().unwrap();
    write(&home.path().join(".claude/projects/-work/s1.jsonl"));
    let sessions = SpaceSessions {
        sessions: Vec::new(),
        integrations: BTreeMap::from([
            ("claude".into(), IntegrationKind::Claude),
            ("custom".into(), IntegrationKind::None),
        ]),
        environments: Vec::new(),
    };
    let environments = [isolated(home.path())];
    let has = |agent: &str, session: &str| {
        has_transcript_in(&environments, &sessions, &agent.into(), &session.into())
    };
    assert_eq!(has("claude", "s1"), Some(true));
    assert_eq!(has("claude", "gone"), Some(false));
    assert_eq!(has("custom", "s1"), None);
    assert_eq!(has("codex", "s1"), None);
}

#[test]
fn a_transcript_is_not_missing_where_its_tool_keeps_no_sessions() {
    let home = tempfile::tempdir().unwrap();
    let sessions = SpaceSessions {
        sessions: Vec::new(),
        integrations: BTreeMap::from([("claude".into(), IntegrationKind::Claude)]),
        environments: Vec::new(),
    };
    let environments = [isolated(home.path())];
    let had = has_transcript_in(&environments, &sessions, &"claude".into(), &"s1".into());
    assert_eq!(had, None);
}

#[test]
fn a_transcript_is_had_where_the_agents_own_environment_keeps_it() {
    let home = tempfile::tempdir().unwrap();
    write(&home.path().join("profile/projects/-work/s1.jsonl"));
    let sessions = SpaceSessions {
        sessions: Vec::new(),
        integrations: BTreeMap::from([("claude".into(), IntegrationKind::Claude)]),
        environments: Vec::new(),
    };
    let configured = BTreeMap::from([(
        crate::env::CLAUDE_CONFIG_DIR.to_owned(),
        home.path().join("profile").into_os_string(),
    )]);
    let own = AgentEnvironment {
        configured: &configured,
        ..isolated(home.path())
    };
    let has = |environments: &[AgentEnvironment]| {
        has_transcript_in(environments, &sessions, &"claude".into(), &"s1".into())
    };
    assert_eq!(has(&[isolated(home.path())]), None);
    assert_eq!(has(&[isolated(home.path()), own]), Some(true));
}

#[test]
fn a_session_whose_directory_cannot_be_named_says_why() {
    let home = tempfile::tempdir().unwrap();
    let sessions = SpaceSessions {
        sessions: vec![reported("claude", "s1", Some("e1"))],
        integrations: BTreeMap::from([("claude".into(), IntegrationKind::Claude)]),
        environments: vec![BTreeMap::from([(
            crate::env::CLAUDE_CONFIG_DIR.to_owned(),
            "relative".to_owned(),
        )])],
    };
    let [transcript] = locate(home.path(), &sessions).try_into().unwrap();
    let error = transcript.error.unwrap();
    assert!(error.contains("absolute"), "{error}");
    assert!(transcript.files.is_empty());
}

fn parsed(kind: IntegrationKind, line: &str) -> Option<Vec<agent_sessions::EventKind>> {
    let mut parser = store(kind).map(Store::parser)?;
    let events = parser.read(Path::new("s.jsonl"), 0, format!("{line}\n").as_bytes());
    Some(events.into_iter().map(|event| event.kind).collect())
}

#[test]
fn each_tool_reads_its_own_format_and_others_none() {
    let said = |text: &str| {
        Some(vec![agent_sessions::EventKind::UserMessage {
            text: text.to_owned(),
        }])
    };

    let claude = parsed(
        IntegrationKind::Claude,
        r#"{"type":"user","message":{"content":"to claude"}}"#,
    );
    let codex = parsed(
        IntegrationKind::Codex,
        r#"{"type":"event_msg","payload":{"type":"user_message","message":"to codex"}}"#,
    );
    let other = parsed(IntegrationKind::None, "{}");

    assert_eq!(claude, said("to claude"));
    assert_eq!(codex, said("to codex"));
    assert_eq!(other, None);
}
