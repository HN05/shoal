use super::*;
use crate::stand_in::{Fixture, herdr::HerdrTab};

#[tokio::test]
async fn a_session_renamed_in_rex_relabels_the_spaces_places() -> Result<()> {
    let fixture = Fixture::with_config("[terminal.herdr]\nenabled = true").await;
    let id = fixture.workspace("login").await.id;
    let tab = HerdrTab::opened_for(&fixture, &id, "login").await;
    let names = Names {
        agents: &fixture.agents,
        daemon: &*fixture.daemon,
    };

    names.rename(&id, &"retries".into()).await?;

    assert_eq!(names.name(&id).await?, Some("retries".into()));
    assert_eq!(tab.label(), "retries");
    Ok(())
}
