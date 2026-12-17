use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn an_acp_session_is_never_carried_for_a_fork_elsewhere() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |supplied| {
        supplied.alone();
        supplied.machines = Box::new(crate::stand_in::machines::Desk);
    })
    .await;
    let text = "[agents.profiles.mock]\ncommand = ['mock-acp']\ntransport = 'acp'\n";
    crate::stand_in::configure(&manager, text).await;
    let repo = manager.repository("repo").await;
    let chat = manager.chat("forked", "chat", Some(&repo), None).await;
    manager.run_named_agent(&chat.id, "mock").await;
    manager.report_session(&chat.id, "ses_1");
    let sessions = manager.paths.acp_sessions(&chat.id);
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("ses_1.jsonl"), "{}\n").unwrap();

    let selector = SpaceSelector::id(&chat.id);
    let sources = manager
        .spaces
        .session_sources_of(&*manager, &selector, &"ses_1".into())
        .await;

    let refusal = format!("{:#}", sources.unwrap_err());
    assert!(refusal.contains("--machine laptop"), "{refusal}");
}
