use super::*;
use crate::protocol::Exit;
use crate::protocol::WorkPlace;
use crate::state::WorkspaceState;

#[test]
fn a_held_back_restart_is_reported_once_after_its_patience() {
    let found = Instant::now();
    assert!(!report_due(
        found,
        false,
        found + PATIENCE - Duration::from_secs(1)
    ));
    assert!(report_due(found, false, found + PATIENCE));
    assert!(!report_due(found, true, found + 2 * PATIENCE));
}

#[test]
fn a_held_back_restart_names_the_work_it_waits_for() {
    let workspace = WorkPlace {
        id: "ws-1".into(),
        number: 3.into(),
        name: "api".parse().unwrap(),
    };
    let work = [Work::Workspace {
        workspace,
        state: WorkspaceState::Preparing,
    }];
    let message = held_back(&work);
    assert!(
        message.contains("once 3 api (preparing) no longer runs"),
        "{message}"
    );
}

/// An update monitor of an executable that `replace` later replaces with
/// another file.
fn monitored(root: &std::path::Path) -> (Update, impl Fn()) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = root.join("shoal");
    let write = {
        let path = path.clone();
        move |contents: &str| {
            let staged = path.with_extension("staged");
            std::fs::write(&staged, contents).unwrap();
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&staged, &path).unwrap();
        }
    };
    write("old");
    let executable = Executable {
        original: FileIdentity::of(&path).unwrap(),
        path,
    };
    let update = Update {
        executable: Arc::new(executable),
        pending: None,
        reported: false,
    };
    (update, move || write("new release"))
}

#[tokio::test]
async fn a_replaced_executable_holds_new_work_back_until_the_running_work_ends() {
    let (root, manager) = crate::daemon::test_support::manager().await;
    let (mut update, replace) = monitored(root.path());
    let running = manager.gates.operation().await;
    assert!(update.quiesce(&manager).await.is_none());
    assert!(manager.gates.exiting().is_none(), "nothing to restart onto");

    replace();
    assert!(update.quiesce(&manager).await.is_none());
    let held = manager.gates.admit().unwrap_err();
    assert_eq!(held.exit, Exit::Restart);

    drop(running);
    assert!(update.quiesce(&manager).await.is_some());
}
