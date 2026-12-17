use super::*;

const VERSION: &str = "zmx\t\t1.0.1\nghostty_vt\tghostty-1.4.1-dev\n\
    socket_dir\t/path with spaces \nlog_dir\t\t/logs\n";

#[test]
fn native_socket_directory_preserves_path_whitespace_and_requires_a_report() -> Result<()> {
    assert_eq!(
        reported_socket_directory(VERSION)?,
        std::path::PathBuf::from("/path with spaces ")
    );
    assert!(reported_socket_directory("socket_dir\t\n").is_err());
    assert!(reported_socket_directory("zmx\t\t1.0.1\n").is_err());
    Ok(())
}

#[test]
fn versions_read_major_minor_and_patch() {
    assert_eq!(parse_version(VERSION), Some((1, 0, 1)));
    assert_eq!(parse_version("zmx\t0.8.1\n"), Some((0, 8, 1)));
    assert_eq!(parse_version("zmx\t\t1.2.0-dev\n"), Some((1, 2, 0)));
    assert_eq!(parse_version("zmx\t\tmain\n"), None);
    assert_eq!(parse_version("socket_dir\t/tmp\n"), None);
    assert!(parse_version("zmx\t\t1.0.0\n").is_some_and(|version| version < OLDEST));
    assert!(parse_version("zmx\t\t1.0.10\n").is_some_and(|version| version >= OLDEST));
}

#[test]
fn list_parses_names_fields_and_labels_after_the_marker() {
    let output = "  name=fix-login\tpid=1\tclients=0\tcreated=1\tcwd=file://host/a\t\
            cmd=shoal internal session\tshoal.agent=claude\tshoal.workspace=w1\n\
            \u{2192} name=other\tpid=2\tclients=1\tcmd=sh -c 'x=y'\n\
            no sessions found in /tmp/zmx-501\n";
    let sessions = parse_list(output);
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].0, "fix-login");
    assert_eq!(field(&sessions[0].1, "shoal.workspace"), Some("w1"));
    assert_eq!(field(&sessions[0].1, "shoal.agent"), Some("claude"));
    assert_eq!(sessions[1].0, "other");
    assert_eq!(field(&sessions[1].1, "clients"), Some("1"));
    assert_eq!(field(&sessions[1].1, "cmd"), Some("sh -c 'x=y'"));
}

#[test]
fn a_session_zmx_cannot_reach_is_refused_rather_than_taken_for_another_owners() -> Result<()> {
    // zmx 1.x lists a session an older zmx started without its labels.
    let sessions = parse_list(
        "  name=old\terr=Unexpected\tstatus=unreachable\n\
         \x20 name=new\tpid=2\tclients=0\tcreated=20\tcwd=file://host/a\tshoal.created=1\n",
    );
    assert!(find(&sessions, "old").is_err());
    assert!(find(&sessions, "new")?.is_some());
    assert!(find(&sessions, "gone")?.is_none());
    Ok(())
}

#[test]
fn a_session_that_did_not_answer_in_time_is_not_blamed_on_another_zmx() {
    let refusal = |error: &str| {
        let sessions = parse_list(&format!("  name=busy\terr={error}\tstatus=unreachable\n"));
        find(&sessions, "busy").map(drop).unwrap_err().to_string()
    };
    let busy = refusal("Timeout");
    assert!(busy.contains("retry"), "{busy}");
    assert!(!busy.contains("end its processes"), "{busy}");
    let foreign = refusal("Unexpected");
    assert!(foreign.contains("end its processes"), "{foreign}");
}

#[test]
fn session_cleanup_is_scoped_to_sessions_this_state_created() -> Result<()> {
    let root = tempfile::tempdir()?;
    let state = root.path().join("state with spaces");
    let other = root.path().join("other-state");
    std::fs::create_dir(&state)?;
    std::fs::create_dir(&other)?;
    let label = state_label(&state)?;
    assert!(!label.contains(char::is_whitespace), "{label}");
    let listed = |labels: &str| parse_list(&format!("name=session\t{labels}\n"));
    for (_, fields) in listed(&format!("{CREATED}\t{label}")) {
        assert!(in_state(&fields, &label));
    }
    for labels in [
        format!("{CREATED}\t{}", state_label(&other)?),
        label.clone(),
        CREATED.into(),
        String::new(),
    ] {
        for (_, fields) in listed(&labels) {
            assert!(!in_state(&fields, &label), "{labels}");
        }
    }
    Ok(())
}

#[test]
fn state_labels_identify_equivalent_paths_and_reject_missing_directories() -> Result<()> {
    let root = tempfile::tempdir()?;
    let state = root.path().join("state with spaces");
    let alias = root.path().join("alias");
    std::fs::create_dir(&state)?;
    std::fs::create_dir(state.join("child"))?;
    std::os::unix::fs::symlink(&state, &alias)?;
    let label = state_label(&state)?;
    assert!(!label.contains(char::is_whitespace), "{label}");
    for equivalent in [
        state.join(""),
        state.join("."),
        state.join("child/.."),
        alias,
        state.canonicalize()?,
    ] {
        assert_eq!(label, state_label(&equivalent)?);
        let sessions = parse_list(&format!(
            "name=ours\t{CREATED}\t{}\n",
            state_label(&equivalent)?
        ));
        for (_, fields) in sessions {
            assert!(in_state(&fields, &label));
        }
    }
    assert_ne!(label, state_label(root.path())?);
    assert!(state_label(&root.path().join("missing")).is_err());
    Ok(())
}

#[test]
fn closing_checks_ownership_even_when_a_name_is_reused() {
    let listed =
        parse_list("name=reused\tshoal.created=1\tshoal.workspace=w1\tshoal.demo=new-launch\n");
    for (_, fields) in listed {
        assert!(owned_by(&fields, &super::super::Owner::Space("w1".into())));
        assert!(!owned_by(&fields, &super::super::Owner::Space("w2".into())));
        assert!(owned_by(
            &fields,
            &super::super::Owner::Demo("new-launch".into())
        ));
        assert!(!owned_by(
            &fields,
            &super::super::Owner::Demo("old-launch".into())
        ));
    }
}

#[test]
fn sessions_the_user_opened_are_never_closed() {
    for (_, fields) in parse_list("name=mine\tshoal.workspace=w1\tshoal.demo=launch\n") {
        assert!(!owned_by(&fields, &super::super::Owner::Space("w1".into())));
        assert!(!owned_by(
            &fields,
            &super::super::Owner::Demo("launch".into())
        ));
    }
}

#[test]
fn a_chat_owns_the_session_it_took_from_a_workspace_or_demo() {
    let sessions = parse_list(
        "name=reused\tshoal.created=1\tshoal.workspace=w1\tshoal.demo=old-launch\tshoal.chat=c1\n",
    );
    for (_, fields) in sessions {
        assert_eq!(space_owner(&fields), Some("c1"));
        assert!(owned_by(&fields, &super::super::Owner::Space("c1".into())));
        assert!(!owned_by(&fields, &super::super::Owner::Space("w1".into())));
        assert!(!owned_by(
            &fields,
            &super::super::Owner::Demo("old-launch".into())
        ));
    }
}
