use super::*;

#[test]
fn register_entry_accepts_only_registration() {
    for action in [RepoMenuAction::AddWorkspace, RepoMenuAction::Register] {
        assert_eq!(
            resolve_action(action, REGISTER_ENTRY).unwrap(),
            RepoMenuAction::Register
        );
    }
    for action in [
        RepoMenuAction::Rename,
        RepoMenuAction::Config,
        RepoMenuAction::Configure,
        RepoMenuAction::Delete,
    ] {
        assert!(resolve_action(action, REGISTER_ENTRY).is_err());
        assert_eq!(resolve_action(action, "repo-id").unwrap(), action);
    }
}

#[test]
fn configure_starts_its_chat_on_this_machine() {
    let Command::Create(CreateCommand::Start(start)) = configure("repo-id") else {
        panic!("configure starts no agent");
    };
    assert_eq!(start.mode, Some(crate::config::modes::ModeName::CONFIGURE));
    assert_eq!(start.machine, Some(MachineSelector::This));
}
