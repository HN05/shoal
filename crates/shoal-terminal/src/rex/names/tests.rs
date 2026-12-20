use std::sync::Mutex;

use super::*;
use crate::managed_rex::fixture;

fn name(text: &str) -> SpaceName {
    SpaceName::parse(text).unwrap()
}

#[test]
fn a_label_renames_its_space_unless_it_is_no_space_name() {
    let work = name("work");
    assert_eq!(change(&work, "work"), Change::Keep);
    assert_eq!(change(&work, "review"), Change::Rename(name("review")));
    assert_eq!(change(&work, ""), Change::Relabel);
    assert_eq!(change(&work, &"x".repeat(41)), Change::Relabel);
    // Rex trims a label; Shoal collapses its spaces, which leaves the name.
    assert_eq!(change(&work, "work "), Change::Relabel);
}

/// The daemon's view of one space, with each rename the follower made.
struct Recorder {
    id: SpaceId,
    name: Mutex<SpaceName>,
    renames: Mutex<Vec<String>>,
}

impl SpaceNames for Recorder {
    fn name<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceName>>> {
        let name = (*id == self.id).then(|| self.name.lock().unwrap().clone());
        Box::pin(async move { Ok(name) })
    }

    fn rename<'a>(&'a self, id: &'a SpaceId, name: &'a SpaceName) -> BoxFuture<'a, Result<()>> {
        assert_eq!(*id, self.id);
        *self.name.lock().unwrap() = name.clone();
        self.renames.lock().unwrap().push(name.to_string());
        Box::pin(async { Ok(()) })
    }
}

async fn label_of(pinned: &fixture::Pinned, session: &str) -> Result<String> {
    let listed = fixture::request(&pinned.endpoint, &["ls", "--json"]).await?;
    let listed: Value = serde_json::from_slice(&listed)?;
    let sessions = listed["sessions"].as_array().cloned().unwrap_or_default();
    let found = sessions
        .iter()
        .find(|listed| listed["session_id"] == session);
    Ok(found
        .map(|listed| listed["label"].as_str().unwrap_or_default().to_owned())
        .unwrap_or_default())
}

async fn eventually(mut done: impl AsyncFnMut() -> Result<bool>) -> Result<()> {
    for _ in 0..100 {
        if done().await? {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    anyhow::bail!("the follower never caught up")
}

#[tokio::test]
async fn labels_and_names_follow_each_other_until_the_last_session_ends() -> Result<()> {
    let Some(pinned) = fixture::pinned().await? else {
        return Ok(());
    };
    let state = pinned.state.clone();
    let block = fixture::new_block(&pinned.endpoint, "stale", &["/bin/sleep", "60"]).await?;
    let session = block.session.as_str().to_owned();
    let space = SpaceId::generate();
    std::fs::create_dir_all(state.join("rex/spaces"))?;
    std::fs::write(state.join("rex/spaces").join(space.as_str()), &session)?;
    let recorder = Recorder {
        id: space.clone(),
        name: Mutex::new(name("work")),
        renames: Mutex::default(),
    };

    let following = follow_session_names(&state, &recorder);
    let checks = async {
        eventually(async || Ok(label_of(&pinned, &session).await? == "work")).await?;
        let input = json!({"session_id": session, "label": "review"}).to_string();
        fixture::request(
            &pinned.endpoint,
            &["api", "call", "session.set_label", &input],
        )
        .await?;
        eventually(async || Ok(*recorder.renames.lock().unwrap() == ["review"])).await?;
        let input = json!({"session_id": session, "label": "my  review"}).to_string();
        fixture::request(
            &pinned.endpoint,
            &["api", "call", "session.set_label", &input],
        )
        .await?;
        eventually(async || Ok(label_of(&pinned, &session).await? == "my review")).await?;

        *recorder.name.lock().unwrap() = name("renamed");
        relabel_space_session(&state, &space, &name("renamed")).await?;
        eventually(async || Ok(label_of(&pinned, &session).await? == "renamed")).await?;
        let input = json!({"session_id": session}).to_string();
        fixture::request(
            &pinned.endpoint,
            &["api", "call", "session.destroy", &input],
        )
        .await?;
        anyhow::Ok(())
    };
    let (followed, checked) = tokio::join!(
        tokio::time::timeout(std::time::Duration::from_secs(30), following),
        checks
    );
    checked?;
    followed??;
    // The follower's own relabel sets the name the space already has.
    assert_eq!(*recorder.renames.lock().unwrap(), ["review", "my review"]);
    Ok(())
}
