use super::*;

fn config(enabled: Option<bool>) -> crate::config::Zellij {
    crate::config::Zellij {
        enabled,
        new_tab: true,
        placement: TabPlacement::Split,
        tab_name: Some("{branch}".into()),
        close_when_done: Some(false),
        nested_zmx: None,
    }
}

#[test]
fn zellij_serves_its_panes_only_once_config_opts_in() {
    assert!(!options(&config(None), HostName::Zmx).enabled);
    assert!(options(&config(None), HostName::Zellij).enabled);
    assert!(options(&config(Some(true)), HostName::Zmx).enabled);
    assert!(!options(&config(Some(false)), HostName::Zellij).enabled);
}

#[test]
fn a_pane_is_at_its_prompt_while_the_users_shell_runs_in_front() {
    let shell = "/usr/bin/zsh";
    let at = |exited, command: Option<&str>| at_prompt(exited, command, shell);
    assert!(at(false, Some(shell)));
    assert!(at(false, Some("-zsh")));
    assert!(at(false, Some(&format!("{shell} -l"))));
    assert!(!at(true, Some(shell)));
    assert!(!at(false, Some("claude --resume")));
    // The shell runs a script or a command rather than its prompt.
    assert!(!at(false, Some(&format!("{shell} script.sh"))));
    assert!(!at(false, Some("zsh -c 'sleep 600'")));
    assert!(!at(false, None));
}

#[tokio::test]
async fn keys_reach_no_pane_whose_server_instance_is_unknown() {
    let place = Origin::created(HostName::Zellij, "repo:terminal_1".into());
    assert!(Zellij.send_keys(&place, "hello\r").await.is_err());
}

#[tokio::test]
async fn a_pane_recorded_without_its_instance_is_no_place_to_rerun_in() {
    let root = tempfile::tempdir().unwrap();
    let place = Origin::created(HostName::Zellij, "repo:terminal_1".into());
    let ran = Zellij
        .run_in_place(
            root.path(),
            &place,
            &["/opt/shoal".into()],
            &[],
            &Default::default(),
        )
        .await
        .unwrap();
    assert!(!ran);
}
