use serde_json::json;

use super::*;
use crate::env::Environment;

#[test]
fn subscription_uses_the_account_id_or_email_in_the_selected_config_directory() {
    let home = tempfile::tempdir().unwrap();
    let work = home.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let env = Environment::from_iter([("CLAUDE_CONFIG_DIR", work.as_os_str())]);
    let environment = AgentEnvironment::inherited(home.path(), &env);
    let account = || of(&[], home.path(), &environment);
    let path = work.join(".claude.json");
    std::fs::write(&path, "{").unwrap();
    assert_eq!(account(), None);
    let mut oauth = json!({"emailAddress": "dev@example.com", "accountUuid": "work-id"});
    std::fs::write(&path, json!({"oauthAccount": oauth}).to_string()).unwrap();
    assert_eq!(account(), Account::new(Login::Subscription, "work-id"));
    oauth["accountUuid"] = Value::Null;
    std::fs::write(&path, json!({"oauthAccount": oauth}).to_string()).unwrap();
    assert_eq!(
        account(),
        Account::new(Login::Subscription, "dev@example.com")
    );
}

#[test]
fn launch_settings_override_inherited_and_saved_keys() {
    let home = tempfile::tempdir().unwrap();
    let env = Environment::from_iter([("ANTHROPIC_API_KEY", "direct")]);
    let environment = AgentEnvironment::inherited(home.path(), &env);
    let account = |settings: &str| {
        let args = ["--settings".into(), settings.into()];
        of(&args, home.path(), &environment)
    };
    assert_eq!(account("{}"), Account::new(Login::ApiKey, "direct"));
    let settings = r#"{"env":{"ANTHROPIC_BASE_URL":"https://gateway","ANTHROPIC_API_KEY":"work"}}"#;
    assert_eq!(account(settings), Account::new(Login::Gateway, "work"));
    assert_eq!(
        account(r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"token"}}"#),
        Account::new(Login::Gateway, "token")
    );
    std::fs::write(
        home.path().join(".claude.json"),
        r#"{"primaryApiKey":"saved"}"#,
    )
    .unwrap();
    assert_eq!(
        account(r#"{"env":{"ANTHROPIC_API_KEY":""}}"#),
        Account::new(Login::ApiKey, "saved")
    );
    assert_eq!(
        account(r#"{"env":{"ANTHROPIC_API_KEY":""},"apiKeyHelper":"helper"}"#),
        None
    );
}
