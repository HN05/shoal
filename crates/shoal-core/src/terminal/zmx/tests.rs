use super::*;
use crate::sessions::zmx::parse_list;
use shoal_ids::space_ids::SpaceId;

#[test]
fn names_fit_the_socket_path_and_skip_taken_ones() {
    let taken = HashSet::from(["fix".to_owned(), "fix-2".to_owned()]);
    assert_eq!(free_name("fix", &taken), "fix-3");
    assert_eq!(free_name("other", &taken), "other");
    assert_eq!(free_name(&"x".repeat(40), &taken), "x".repeat(MAX_NAME_LEN));
    assert_eq!(
        free_name("Fix login: 2 tests", &taken),
        "Fix-login--2-tests"
    );
}

#[test]
fn relabelling_replaces_the_other_owner_kind_and_a_demo() {
    assert_eq!(
        replacement_labels(Owner::Workspace(&SpaceId::from("w1"))),
        "shoal.workspace=w1 shoal.chat= shoal.demo="
    );
    assert_eq!(
        replacement_labels(Owner::Chat(&SpaceId::from("c1"))),
        "shoal.chat=c1 shoal.workspace= shoal.demo="
    );
}

#[test]
fn a_watch_follows_only_the_session_it_began_with() {
    let sessions = parse_list(
        "  name=fix\tpid=7\tcreated=100\tshoal.workspace=w1\n\
         \x20 name=other\tpid=8\tcreated=100\tshoal.workspace=w2\n\
         \x20 name=bare\tpid=9\tcreated=100\n",
    );
    let watched = |id: &str, instance: Option<&str>| Watched {
        id: id.into(),
        workspace: "w1".into(),
        instance: instance.map(str::to_owned),
    };
    let hosts = |place| hosts(&sessions, &place).unwrap();
    assert_eq!(instance(&sessions[0].1), "7:100");
    assert!(hosts(watched("fix", Some("7:100"))));
    assert!(hosts(watched("fix", None)));
    // A later session of the same workspace under the same name.
    assert!(!hosts(watched("fix", Some("6:90"))));
    // Another workspace's session, an unlabelled one, or none at all.
    assert!(!hosts(watched("other", None)));
    assert!(!hosts(watched("bare", None)));
    assert!(!hosts(watched("gone", None)));
}

#[test]
fn a_watch_neither_follows_nor_loses_a_session_zmx_cannot_reach() {
    let sessions = parse_list("  name=fix\terr=Unexpected\tstatus=unreachable\n");
    let watched = Watched {
        id: "fix".into(),
        workspace: "w1".into(),
        instance: None,
    };
    assert!(hosts(&sessions, &watched).is_err());
}

#[test]
fn a_failed_demo_worker_ends_its_shell() -> Result<()> {
    let command = session_command(&["false"], &NewSession::default());
    let root = tempfile::tempdir()?;
    let marker = root.path().join("shell-survived");
    let status = std::process::Command::new("sh")
        .args([
            "-c",
            &format!("{}\ntouch \"$1\"", command.trim_end_matches('\r')),
            "sh",
        ])
        .arg(&marker)
        .status()?;
    assert!(!status.success());
    assert!(!marker.exists());
    Ok(())
}

#[test]
fn a_recorded_session_is_only_the_instance_it_recorded() {
    let sessions = parse_list("  name=shared\tpid=2\tcreated=20\n");
    let fields = &sessions[0].1;
    let mut place = Origin::created(HostName::Zmx, "shared".into());
    assert!(is_instance(fields, &place));
    place.instance = Some("2:20".into());
    assert!(is_instance(fields, &place));
    place.instance = Some("1:10".into());
    assert!(!is_instance(fields, &place));
}

#[test]
fn a_stalled_start_shows_the_screen_up_to_its_last_text() {
    let screen: String = (1..=12).map(|line| format!("line {line}\n")).collect();
    let shown = last_lines(&format!("{screen}\n   \n"));
    assert!(shown.starts_with("line 3\n"), "{shown}");
    assert!(shown.ends_with("line 12"), "{shown}");
    assert_eq!(last_lines("\n\n"), "");
}
