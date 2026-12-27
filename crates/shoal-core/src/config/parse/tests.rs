use super::*;
use shoal_protocol::keep_awake::KeepAwake;

fn message(error: Error) -> String {
    error.to_string()
}

#[test]
fn the_global_file_splits_into_machine_and_repository_settings() {
    let GlobalFile {
        machine,
        repository,
    } = global(
        "agents.default = 'claude'\n[machine]\nkeep_awake = 'work'\n[cleanup.auto]\nenabled = false\n",
    )
    .unwrap();
    assert_eq!(machine.read().unwrap().keep_awake, KeepAwake::Work);
    assert!(repository.agents.default.is_some());
    assert_eq!(repository.cleanup.auto.enabled, Some(false));
}

#[test]
fn unknown_keys_fail_with_their_position_in_either_part() {
    let error =
        message(global("terminal.focus = true\n[machine]\nkeep_awak = true\n").unwrap_err());
    assert!(error.contains("line 3, column 1"), "{error}");
    let error = message(global("[terminal.herdr]\nenabld = true\n").unwrap_err());
    assert!(error.contains("line 2, column 1"), "{error}");
    let error = message(repository("[terminal.rex]\n\nnew_windw = true\n").unwrap_err());
    assert!(error.contains("line 3, column 1"), "{error}");
}

#[test]
fn keys_in_the_wrong_file_name_the_file_they_belong_in() {
    let error =
        message(repository("terminal.focus = true\n[machine]\nkeep_awake = 'work'\n").unwrap_err());
    assert!(error.contains("line 2"), "{error}");
    assert!(error.contains("[machine]"), "{error}");
}

#[test]
fn removed_settings_are_refused() {
    assert!(global("[machine.bitbucket]\ntoken_command = ['security']\n").is_err());
    for text in [
        "[agent.forge_clis]\nfj = '~/fj'\n",
        "[idle_stop]\nenabled = true\n",
        "[agent]\nmax_running = 2\n",
    ] {
        assert!(global(text).is_err());
        assert!(repository(text).is_err());
    }
    for (text, replacement) in [
        ("[agents.codex]\ndefault_mode = 'cli'\n", "app.default"),
        ("[idle_stop]\nenabled = true\n", "[sleep] enabled"),
        ("[sleep]\nidle = true\n", "[sleep] enabled"),
        ("[review]\nagent = 'codex'\n", "[modes.review.agents]"),
        ("[review]\npost = false\n", "shoal review publish"),
        (
            "[terminal.happy]\nenabled = false\n",
            "[agents.profiles.happy]",
        ),
        ("[machine]\nmax_agents = 3\n", "machine.max_heavy_agents"),
        ("agent.max_running = 2\n", "agents.max_heavy_running"),
        ("[gate]\nfallback_agent = 'codex'\n", "[gate] ranking"),
        (
            "[machine.agents.claude]\nproxy = 'p'\n",
            "[agents.profiles.<name>]",
        ),
    ] {
        let error = message(global(text).unwrap_err());
        assert!(error.contains(replacement), "{error}");
    }
    let error = message(repository("[issue]\nplan_label = 'needs-plan'\n").unwrap_err());
    assert!(error.contains("[modes.NAME]"), "{error}");
}

#[test]
fn renamed_forge_logins_are_refused_at_any_host() {
    let text = "[machine.forges.\"a.example\"]\nuser_token = 'a'\n\
                [machine.forges.\"b.example\"]\ntype = 'bitbucket'\nemail = 'me@example.com'\n";
    let error = message(global(text).unwrap_err());
    assert!(error.contains("line 5"), "{error}");
    assert!(error.contains("user_email"), "{error}");
    let error = message(global("[machine.forges.\"a.example\"]\ntoken = 'a'\n").unwrap_err());
    assert!(error.contains("user_token"), "{error}");
}

#[test]
fn old_agent_tables_and_dotted_keys_name_their_replacements() {
    for (text, replacement) in [
        ("[agent]\ndefault = 'codex'", "[agents]"),
        ("agent.effort = 'high'", "[agents.profiles.<name>]"),
        (
            "[agents.claude]\nmodel = 'opus'",
            "[agents.profiles.claude]",
        ),
        (
            "agents.custom.command = ['run']",
            "[agents.profiles.custom]",
        ),
        (
            "agents.copy = { same_as = 'codex' }",
            "[agents.profiles.copy]",
        ),
    ] {
        for error in [global(text).unwrap_err(), repository(text).unwrap_err()] {
            let error = message(error);
            assert!(error.contains(replacement), "{error}");
            assert!(error.contains("line 1"), "{error}");
        }
    }
}

#[test]
fn agent_options_reject_unknown_fields_at_the_key() {
    for text in [
        "[agents]\neffrot = 'high'",
        "[agents.profiles.codex]\neffrot = 'high'",
        "[agents.profiles.codex]\ndefault = 'claude'",
    ] {
        let error = message(repository(text).unwrap_err());
        assert!(error.contains("line 2, column 1"), "{error}");
        assert!(error.contains("unknown field"), "{error}");
    }
}
