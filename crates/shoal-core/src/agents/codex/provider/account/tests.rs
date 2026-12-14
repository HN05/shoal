use serde_json::json;

use super::*;
use crate::env::Environment;

#[test]
fn the_login_mode_selects_the_account_when_auth_holds_both() {
    let mut auth = json!({"OPENAI_API_KEY":"key", "tokens":{"account_id":"team"}});
    assert_eq!(saved(&auth, false), Account::new(Login::ApiKey, "key"));
    auth["auth_mode"] = json!("chatgpt");
    assert_eq!(
        saved(&auth, false),
        Account::new(Login::Subscription, "team")
    );
    auth["auth_mode"] = json!("apikey");
    assert_eq!(saved(&auth, true), Account::new(Login::Gateway, "key"));
    auth["auth_mode"] = json!("other");
    assert_eq!(saved(&auth, false), None);
}

#[test]
fn the_selected_provider_and_store_decide_whether_to_use_auth_json() {
    let home = tempfile::tempdir().unwrap();
    let codex = home.path().join("work");
    std::fs::create_dir(&codex).unwrap();
    let env = Environment::from_iter([
        ("CODEX_HOME", codex.as_os_str()),
        ("TEAM_KEY", "gateway".as_ref()),
    ]);
    let environment = AgentEnvironment::inherited(home.path(), &env);
    let account = |args: &[&str]| {
        let command: Vec<_> = args.iter().map(OsString::from).collect();
        of(&command, home.path(), &environment)
    };
    assert_eq!(account(&[]), None);
    std::fs::write(
        codex.join("auth.json"),
        r#"{"tokens":{"account_id":"team"}}"#,
    )
    .unwrap();
    std::fs::write(
        codex.join("config.toml"),
        "[profiles.work]\nmodel_provider='work'\n[model_providers.work]\nenv_key='TEAM_KEY'",
    )
    .unwrap();
    assert_eq!(account(&[]), Account::new(Login::Subscription, "team"));
    assert_eq!(
        account(&["-p", "work"]),
        Account::new(Login::Gateway, "gateway")
    );
    assert_eq!(account(&["-c", "cli_auth_credentials_store=keyring"]), None);
    assert_eq!(account(&["-c", "model_provider=local"]), None);
}
