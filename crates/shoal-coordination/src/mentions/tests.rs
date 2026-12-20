use std::path::Path;

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::code::NewCodeRef;
use shoal_protocol::protocol::AlertTarget;
use shoal_protocol::references::{Mention, Mentioned, WrittenIn, rendered_mentions};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{Thread, ThreadOpening};
use shoal_selectors::{Selector, Written};

use crate::daemon::Entities;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::threads::tests::{Tree, caller, full, open, post, tree_supplying};

/// Entities in which only `pr42` names something: PR 42 of repository 12.
/// The caller cannot reach `s9`.
struct OnePr;

impl Entities for OnePr {
    fn mention<'a>(
        &'a self,
        _: &'a Caller,
        _: Option<&'a Path>,
        written: Written,
    ) -> BoxFuture<'a, Result<Mention>> {
        Box::pin(async move {
            if written.selector == "s9" {
                let message = "s9 is outside your reach".to_owned();
                Err(OutsideReach {
                    asking: Vec::new(),
                    message,
                })?;
            }
            if written.selector != "pr42" {
                bail!("{} names no entity", written.selector);
            }
            let selector: Selector = "r12/pr42".parse()?;
            Ok(Mention {
                written: written.selector,
                selector: selector.into(),
                entities: vec![Mentioned {
                    selector,
                    numbers: Vec::new(),
                    kind: selector.kind(),
                    name: Some("Fix login".into()),
                    state: Some("open".into()),
                    url: None,
                }],
                total: 1,
            })
        })
    }
}

async fn one_pr_tree() -> Tree {
    tree_supplying(|supplied| supplied.entities = Box::new(OnePr)).await
}

async fn post_as(tree: &Tree, thread: &Thread, text: &str) -> Result<Thread> {
    tree.fixture
        .coordination
        .post_to_thread(
            &*tree.fixture.daemon,
            &caller(&tree.child),
            full(thread),
            post(text),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
}

/// How many entity references each unread alert of `id` carries.
fn references_of(fixture: &Fixture, id: &SpaceId) -> Vec<usize> {
    let state = fixture.store().state();
    let kept = shoal_daemon_base::alerts::of_recipient(&state, Some(id)).into_iter();
    let unread = kept.filter(|kept| !kept.read);
    unread.map(|kept| kept.references().len()).collect()
}

#[tokio::test]
async fn a_post_keeps_what_its_text_references_and_its_alert_carries_it() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, &caller(&tree.child), None).await;
    let posted = post_as(&tree, &thread, "See [[pr42]], not `[[pr7]]`.").await;
    let posted = posted.unwrap();
    let last = posted.posts.last().unwrap();
    assert_eq!(last.mentions().count(), 1, "{last:?}");
    assert_eq!(
        last.rendered_text(),
        "See r12/pr42 (Fix login, open), not `[[pr7]]`."
    );
    assert_eq!(references_of(&tree.fixture, &tree.parent.id), [1]);
}

#[tokio::test]
async fn an_amended_post_keeps_what_its_new_text_references() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, &caller(&tree.child), None).await;
    post_as(&tree, &thread, "Fixed.").await.unwrap();
    let child = caller(&tree.child);
    let amended = tree.fixture.coordination.amend_post(
        &*tree.fixture.daemon,
        &child,
        full(&thread),
        1,
        "Fixed in [[pr42]].".into(),
        &WrittenIn::HERE,
    );
    let amended = amended.await.unwrap();
    let first = &amended.posts[0];
    assert_eq!(
        first.rendered_text(),
        "Fixed in r12/pr42 (Fix login, open)."
    );
}

#[tokio::test]
async fn a_post_whose_reference_names_nothing_is_refused() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, &caller(&tree.child), None).await;
    let refused = post_as(&tree, &thread, "Fixed in [[pr7]]")
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("[[pr7]]"), "{refused:#}");
    let misspelt = post_as(&tree, &thread, "Ask [[space3]]").await.unwrap_err();
    assert!(format!("{misspelt:#}").contains("s3"), "{misspelt:#}");
    let outside = post_as(&tree, &thread, "Ask [[s9]]").await.unwrap_err();
    assert!(
        outside.downcast_ref::<OutsideReach>().is_some(),
        "a reference outside the caller's reach keeps the refusal that asks for approval: \
         {outside:#}"
    );
}

#[tokio::test]
async fn an_alert_sent_down_keeps_what_its_text_references() {
    let tree = one_pr_tree().await;
    let to = AlertTarget::Space {
        space: SpaceSelector::id(&tree.child.id),
    };
    let parent = caller(&tree.parent);
    let sent = tree.fixture.coordination.send_alert(
        &*tree.fixture.daemon,
        &parent,
        to,
        "Rebase onto [[pr42]]".into(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    sent.await.unwrap();
    assert_eq!(references_of(&tree.fixture, &tree.child.id), [1]);
}

/// The unread alerts of `id`, each in plain text from its kept references.
fn rendered_alerts(fixture: &Fixture, id: &SpaceId) -> Vec<String> {
    let state = fixture.store().state();
    let kept = shoal_daemon_base::alerts::of_recipient(&state, Some(id)).into_iter();
    (kept.filter(|kept| !kept.read))
        .map(|kept| rendered_mentions(kept.message(), kept.references()))
        .collect()
}

#[tokio::test]
async fn an_invite_quotes_earlier_posts_with_their_references() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, &caller(&tree.child), None).await;
    let thread = post_as(&tree, &thread, "See [[pr42]]").await.unwrap();
    let (parent, sibling) = (caller(&tree.parent), [SpaceSelector::id(&tree.sibling.id)]);
    let invite = tree.fixture.coordination.invite_to_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        &sibling,
        Some("Look at [[pr7]]".into()),
        &WrittenIn::HERE,
    );
    let refused = invite.await.unwrap_err();
    assert!(format!("{refused:#}").contains("[[pr7]]"), "{refused:#}");
    let invite = tree.fixture.coordination.invite_to_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        &sibling,
        Some("Look at [[pr42]] too".into()),
        &WrittenIn::HERE,
    );
    let invited = invite.await.unwrap();
    assert_eq!(invited.posts.last().unwrap().mentions().count(), 1);
    let received = rendered_alerts(&tree.fixture, &tree.sibling.id);
    let quoted = "See r12/pr42 (Fix login, open)";
    assert!(
        received.iter().any(|alert| alert.contains(quoted)),
        "{received:?}"
    );
}

#[tokio::test]
async fn an_invite_quotes_a_post_opening_with_a_code_fence_apart_from_later_ones() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, &caller(&tree.child), None).await;
    let thread = post_as(&tree, &thread, "~~~\nshoal view\n~~~")
        .await
        .unwrap();
    let thread = post_as(&tree, &thread, "See [[pr42]]").await.unwrap();
    let (parent, sibling) = (caller(&tree.parent), [SpaceSelector::id(&tree.sibling.id)]);
    let invite = tree.fixture.coordination.invite_to_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        &sibling,
        None,
        &WrittenIn::HERE,
    );
    invite.await.unwrap();
    let received = rendered_alerts(&tree.fixture, &tree.sibling.id);
    assert!(
        received
            .iter()
            .any(|alert| alert.contains("See r12/pr42 (Fix login, open)")),
        "{received:?}"
    );
}

#[tokio::test]
async fn an_invite_keeps_an_unmatched_backtick_from_pairing_with_a_later_post() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, &caller(&tree.child), None).await;
    let thread = post_as(&tree, &thread, "Run `shoal view").await.unwrap();
    let thread = post_as(&tree, &thread, "See [[pr42]], then `shoal ready`")
        .await
        .unwrap();
    let (parent, sibling) = (caller(&tree.parent), [SpaceSelector::id(&tree.sibling.id)]);
    let invite = tree.fixture.coordination.invite_to_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        &sibling,
        None,
        &WrittenIn::HERE,
    );
    invite.await.unwrap();
    let received = rendered_alerts(&tree.fixture, &tree.sibling.id);
    assert!(
        received
            .iter()
            .any(|alert| alert.contains("See r12/pr42 (Fix login, open)")),
        "{received:?}"
    );
}

#[tokio::test]
async fn an_invite_quotes_a_list_post_as_its_writer_wrote_it() {
    let tree = one_pr_tree().await;
    let child = caller(&tree.child);
    let thread = open(&tree.fixture, &child, None).await;
    let thread = post_as(&tree, &thread, "- Fix:\n\n    See [[pr42]]")
        .await
        .unwrap();
    let (parent, sibling) = (caller(&tree.parent), [SpaceSelector::id(&tree.sibling.id)]);
    let invite = tree.fixture.coordination.invite_to_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        &sibling,
        None,
        &WrittenIn::HERE,
    );
    invite.await.unwrap();
    let received = rendered_alerts(&tree.fixture, &tree.sibling.id);
    assert!(
        received
            .iter()
            .any(|alert| alert.contains("See r12/pr42 (Fix login, open)")),
        "{received:?}"
    );
}

#[tokio::test]
async fn the_users_notice_of_a_post_renders_its_references() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, Caller::root(), Some(&tree.child)).await;
    post_as(&tree, &thread, "See [[pr42]]").await.unwrap();
    let unread = tree.fixture.notifications.list(true, 50).await.unwrap();
    let kept: Vec<(&str, usize)> = (unread.iter())
        .map(|alert| (alert.message.as_str(), alert.references.len()))
        .collect();
    assert!(
        kept.iter()
            .any(|kept| kept.0.contains("See r12/pr42 (Fix login, open)") && kept.1 == 0),
        "{kept:?}"
    );
}

#[tokio::test]
async fn an_agent_reads_a_reference_after_a_backtick_that_pairs_with_none() {
    let tree = one_pr_tree().await;
    let child = caller(&tree.child);
    let thread = open(&tree.fixture, &child, None).await;
    post_as(&tree, &thread, "Run `then [[pr42]]").await.unwrap();
    let received = rendered_alerts(&tree.fixture, &tree.parent.id);
    assert!(
        received
            .iter()
            .any(|alert| alert.contains("Run `then r12/pr42 (Fix login, open)")),
        "{received:?}"
    );
}

#[tokio::test]
async fn the_users_notice_renders_a_reference_before_joining_the_posts_lines() {
    let tree = one_pr_tree().await;
    let thread = open(&tree.fixture, Caller::root(), Some(&tree.child)).await;
    let text = "Run `shoal view\n\nSee [[pr42]], then `shoal ready`";
    post_as(&tree, &thread, text).await.unwrap();
    let unread = tree.fixture.notifications.list(true, 50).await.unwrap();
    let texts: Vec<String> = unread
        .iter()
        .map(|alert| alert.rendered_message())
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text.contains("See r12/pr42 (Fix login, open)")),
        "{texts:?}"
    );
}

#[tokio::test]
async fn a_text_for_another_machine_writes_its_references_by_whole_selector() {
    let tree = one_pr_tree().await;
    let child = caller(&tree.child);
    let rendered = tree.fixture.coordination.rendered_whole(
        &*tree.fixture.daemon,
        &child,
        &WrittenIn::HERE,
        "See [[pr42]], not `[[pr7]]`",
    );
    assert_eq!(
        rendered.await.unwrap(),
        "See r12/pr42 (Fix login, open), not `[[pr7]]`"
    );
}

#[tokio::test]
async fn a_comment_for_another_machine_writes_its_references_by_whole_selector() {
    let tree = one_pr_tree().await;
    let child = caller(&tree.child);
    let opening = ThreadOpening {
        body: Some("Rebase onto [[pr42]]".into()),
        ..ThreadOpening::named("Which base?")
    };
    let rendered = tree.fixture.coordination.rendered_opening(
        &*tree.fixture.daemon,
        &child,
        &opening,
        &WrittenIn::HERE,
    );
    let rendered = rendered.await.unwrap();
    assert_eq!(
        rendered.post_text(),
        Some("Rebase onto r12/pr42 (Fix login, open)")
    );
}

#[tokio::test]
async fn a_text_written_in_plain_text_parses_no_reference_whatever_brackets_it_holds() {
    let tree = one_pr_tree().await;
    let child = caller(&tree.child);
    let thread = open(&tree.fixture, &child, None).await;
    let text = "See r12/pr7 (Parse [[selector]], open)";
    let posted = tree.fixture.coordination.post_to_thread(
        &*tree.fixture.daemon,
        &child,
        full(&thread),
        post(text),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::PlainText,
    );
    let posted = posted.await.unwrap();
    let last = posted.posts.last().unwrap();
    assert_eq!(
        (last.post.text.as_str(), last.mentions().count()),
        (text, 0)
    );
}

/// A thread whose one post, which the child wrote as plain text, holds
/// `[[r12/pr42]]` as text.
async fn thread_with_a_plain_bracket(tree: &Tree) -> Thread {
    let child = caller(&tree.child);
    let thread = open(&tree.fixture, &child, None).await;
    let posted = tree.fixture.coordination.post_to_thread(
        &*tree.fixture.daemon,
        &child,
        full(&thread),
        post("Not [[r12/pr42]]"),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::PlainText,
    );
    posted.await.unwrap()
}

fn assert_the_plain_bracket_stays_text(received: &[String]) {
    assert!(
        received.iter().any(|alert| {
            alert.contains("Not [[r12/pr42]]") && alert.contains("See r12/pr42 (Fix login, open)")
        }),
        "{received:?}"
    );
}

#[tokio::test]
async fn an_invites_note_leaves_a_quoted_posts_plain_bracket_as_text() {
    let tree = one_pr_tree().await;
    let thread = thread_with_a_plain_bracket(&tree).await;
    let (parent, sibling) = (caller(&tree.parent), [SpaceSelector::id(&tree.sibling.id)]);
    let invite = tree.fixture.coordination.invite_to_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        &sibling,
        Some("See [[pr42]]".into()),
        &WrittenIn::HERE,
    );
    invite.await.unwrap();
    assert_the_plain_bracket_stays_text(&rendered_alerts(&tree.fixture, &tree.sibling.id));
}

#[tokio::test]
async fn a_forwards_note_leaves_a_quoted_posts_plain_bracket_as_text() {
    let tree = one_pr_tree().await;
    let thread = thread_with_a_plain_bracket(&tree).await;
    let (parent, sibling) = (caller(&tree.parent), SpaceSelector::id(&tree.sibling.id));
    let forward = tree.fixture.coordination.forward_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        Some(&sibling),
        Some("See [[pr42]]".into()),
        false,
        &WrittenIn::HERE,
    );
    forward.await.unwrap();
    assert_the_plain_bracket_stays_text(&rendered_alerts(&tree.fixture, &tree.sibling.id));
}

#[tokio::test]
async fn a_snippet_beside_a_quoted_reference_reads_as_written() {
    let tree = one_pr_tree().await;
    let child = caller(&tree.child);
    let thread = open(&tree.fixture, &child, None).await;
    let snippet = "// [[r12/pr42]]\n\n// \\[[pr7]]\n";
    let code = NewCodeRef {
        path: tree.child.path.join("notes.rs"),
        lines: Some("1-3".parse().unwrap()),
        contents: Some(snippet.into()),
    };
    let posted = tree.fixture.coordination.post_to_thread(
        &*tree.fixture.daemon,
        &child,
        full(&thread),
        post("See [[pr42]]"),
        Vec::new(),
        vec![code],
        Vec::new(),
        &WrittenIn::HERE,
    );
    let thread = posted.await.unwrap();
    let (parent, sibling) = (caller(&tree.parent), SpaceSelector::id(&tree.sibling.id));
    let forward = tree.fixture.coordination.forward_thread(
        &*tree.fixture.daemon,
        &parent,
        full(&thread),
        Some(&sibling),
        None,
        false,
        &WrittenIn::HERE,
    );
    forward.await.unwrap();
    let received = rendered_alerts(&tree.fixture, &tree.sibling.id);
    let forwarded = received.last().unwrap();
    for expected in [
        "See r12/pr42 (Fix login, open)",
        "\n    // [[r12/pr42]]\n\n    // \\[[pr7]]",
    ] {
        assert!(forwarded.contains(expected), "{forwarded}");
    }
}
