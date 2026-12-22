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
    stand_in::{Fixture, outbox::Outbox},
    threads::{
        records::{self, NewThread, Opener},
        tests::{caller, finding, open, post, tree, tree_supplying},
    },
};
use shoal_protocol::hub::{notices::Fallback, routing::ToldRecord};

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
    let thread = open(fixture, &caller(&tree.beside), None).await;
    let poster = poster(&tree.beside, Side::Opener, &thread.holder);
    let follow_ups = record(fixture, thread.id, poster, Vec::new()).await;
    let mut expected = FollowUps::wake(Wake::Threads);
    expected.alert_user();
    assert_eq!(follow_ups, expected);
}

#[tokio::test]
async fn a_post_to_a_space_elsewhere_records_its_alert_for_the_hub_in_the_post_s_write() {
    let outbox = Outbox::default();
    let recorded = outbox.clone();
    let tree = tree_supplying(|daemon| daemon.notice_records = Box::new(recorded)).await;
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
    let expected = FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::HubOutbox));
    assert_eq!(follow_ups, expected);
    let [(told, fallback)] = outbox.events().try_into().unwrap();
    assert_eq!((&told.above, fallback), (&far.id, Fallback::User));
    let ToldRecord::Thread {
        agent,
        workspace_note,
        ..
    } = &told.record
    else {
        panic!("{:?}", told.record);
    };
    assert!(agent.contains("Which port?"), "{agent}");
    assert!(
        workspace_note.contains("shoal thread switch"),
        "{workspace_note}"
    );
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
