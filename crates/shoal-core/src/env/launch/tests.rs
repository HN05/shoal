use super::*;

#[test]
fn reads_only_nonempty_markers() {
    let env = Environment::from_iter([(QUEUE_ENTRY, "entry"), (ENDS_SESSION, "1")]);
    let launch = Launch::handed(&env.with([(OPENED_CHAT_PLACE, "")]));
    assert_eq!(
        launch.queue_entry,
        Some(QueueEntryId::from("entry".to_owned()))
    );
    assert!(launch.ends_session);
    assert!(!launch.opened_chat_place);
    assert_eq!(Launch::handed(&Environment::default()), Launch::default());
}

#[test]
fn a_session_it_ends_reports_success() {
    let ends = Launch {
        ends_session: true,
        ..Launch::default()
    };
    assert_eq!(ends.session_exit_code(3), 0);
    assert_eq!(Launch::default().session_exit_code(3), 3);
}

#[test]
fn children_go_without_the_queue_entry_handed_to_this_process() {
    let mut command = std::process::Command::new("true");
    withhold_own(&mut command);
    let entry = (command.get_envs()).find(|(name, _)| *name == QUEUE_ENTRY);
    assert_eq!(entry, Some((std::ffi::OsStr::new(QUEUE_ENTRY), None)));
}
