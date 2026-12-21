use super::*;
use crate::managed_rex::fixture;
use anyhow::Result;

#[test]
fn lua_strings_escape_quotes_backslashes_and_control_characters() {
    assert_eq!(lua_string("a\"b\\c\nd"), r#""a\"b\\c\010d""#);
}

/// Rex reads the rule as one that trusts Shoal's command for any execution.
#[tokio::test]
async fn rex_trusts_the_resume_command_of_its_state_directory() -> Result<()> {
    let Some(server) = fixture::pinned().await? else {
        return Ok(());
    };
    let config = server.state.join("rex").join("init.lua");
    let checked = fixture::request(
        &server.endpoint,
        &["config", "check", config.to_str().unwrap()],
    )
    .await?;
    let checked = String::from_utf8(checked)?;
    let prefix = shoal_core::workers::resume_here_prefix(&server.state);
    let words: Vec<_> = prefix.iter().map(|word| word.to_str().unwrap()).collect();
    let command = format!("command: {} <uuid>", words.join(" "));
    assert!(
        checked.contains("shoal (init.lua:1)") && checked.contains(&command),
        "{checked}"
    );
    Ok(())
}
