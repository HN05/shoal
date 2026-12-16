use shoal_protocol::references::WrittenIn;
use std::collections::BTreeSet;

use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    code::CodeAt,
    threads::{Holder, Sender, Side, ThreadKind, ThreadSpace},
};

use super::{Attached, Poster, record_post};
use crate::{
    code::NewCode,
    follow_ups::{FollowUp, FollowUps},
    model::Workspace,
    stand_in::Fixture,
    threads::{
        records::{self, NewThread, Opener},
        tests::{caller, finding, open, post, tree},
    },
};

/// What follows recording a post that `poster` makes in the thread `id`,
/// pointing at `code`.
async fn record(fixture: &Fixture, id: i64, poster: Poster, code: Vec<NewCode>) -> FollowUps {
    let records = fixture.daemon.clone();
    (fixture.store())
        .write(move |tx| {
            let attached = Attached {
                code: &code,
                ..Attached::default()
            };
            let text = post("Which port?");
            let (_, follow_ups) = record_post(tx, id, &poster, &text, attached, false, &*records)?;
            Ok(follow_ups)
        })
        .await
        .unwrap()
}

/// `workspace` posting on `side` of a thread `seen` holds.
fn poster(workspace: &Workspace, side: Side, seen: &Holder) -> Poster {
    Poster {
        side: Some(side),
        sender: Sender::Space,
        space: Some(ThreadSpace::here(workspace.id.clone())),
        seen: seen.clone(),
    }
}

#[tokio::test]
async fn a_post_to_a_space_s_agent_wakes_the_waits_for_its_messages() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.child), None).await;
    let poster = poster(&tree.child, Side::Opener, &thread.holder);
    let follow_ups = record(fixture, thread.id, poster, Vec::new()).await;
    let expected = FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages));
    assert_eq!(follow_ups, expected);
}

#[tokio::test]
async fn a_post_to_the_user_wakes_whoever_follows_the_user_s_alerts() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    // Without an agent above it, the space asks the user.
    let thread = open(fixture, &caller(&tree.beside), None).await;
    let poster = poster(&tree.beside, Side::Opener, &thread.holder);
    let follow_ups = record(fixture, thread.id, poster, Vec::new()).await;
    let mut expected = FollowUps::wake(Wake::Threads);
    expected.alert_user();
    assert_eq!(follow_ups, expected);
}

#[tokio::test]
async fn a_post_to_a_space_elsewhere_passes_its_alert_up_there() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (child, far) = (
        tree.child.id.clone(),
        ThreadSpace::here(SpaceId::from("far")),
    );
    let opener = ThreadSpace::here(child.clone());
    let held = far.clone();
    let id = (fixture.store())
        .write(move |tx| {
            let new = NewThread {
                kind: ThreadKind::Question,
                finding: None,
                held: false,
                name: "Which port?",
                opener: Opener::Space(&opener),
                space_id: &child,
                holder: Some(&held),
            };
            records::insert_thread(tx, &new)
        })
        .await
        .unwrap();
    let poster = poster(&tree.child, Side::Opener, &Holder::Space(far.clone()));
    let follow_ups = record(fixture, id, poster, Vec::new()).await;
    let passed: Vec<&SpaceId> = (follow_ups.calls().iter())
        .filter_map(|call| match call {
            FollowUp::PassUp(elsewhere) => Some(&elsewhere.to),
            _ => None,
        })
        .collect();
    assert_eq!(passed, [&far.id]);
}

#[tokio::test]
async fn a_post_in_a_finding_keeps_its_code_s_versions_and_wakes_its_reviewer() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = finding(fixture, &tree.child, &tree.sibling).await;
    let repository = tree.child.repository_id().clone();
    let code = NewCode {
        space_id: tree.child.id.clone(),
        space_name: tree.child.name.clone(),
        repository_id: repository.clone(),
        commit: None,
        at: CodeAt {
            path: "README.md".into(),
            lines: None,
            blob: None,
        },
        snippet: None,
    };
    let poster = poster(&tree.child, Side::Holder, &thread.holder);
    let follow_ups = record(fixture, thread.id, poster, vec![code]).await;
    let spaces = BTreeSet::from([tree.child.id.clone()]);
    let expected = (FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages)))
        .then(FollowUp::KeepCodeVersions(repository, spaces));
    assert_eq!(follow_ups, expected);
}

#[tokio::test]
async fn the_user_posts_after_the_space_a_thread_was_opened_in_goes() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let root = crate::scope::Caller::root();
    let thread = open(fixture, root, Some(&tree.child)).await;
    let forwarded =
        crate::threads::tests::forward(fixture, &caller(&tree.child), &thread, Some(&tree.sibling))
            .await
            .unwrap();
    let theirs = forwarded.number_of(&tree.sibling.id).unwrap();
    fixture.forget(&tree.child.id).await;
    let posted = fixture
        .coordination
        .post_to_thread(
            &**fixture,
            root,
            shoal_protocol::threads::ThreadNumber::Full(theirs),
            post("Which port?"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    assert_eq!(posted.posts.last().unwrap().post.text, "Which port?");
}
