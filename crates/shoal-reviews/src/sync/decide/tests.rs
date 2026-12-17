use shoal_protocol::reviews::Severity;
use shoal_protocol::threads::{Outcome, Resolution, Sender};
use shoal_protocol::time::UnixTime;

use super::*;
use crate::reviews::ReviewId;

const AGENT: &str = "shoal-bot";

fn link(resolved: bool) -> StoredLink {
    StoredLink {
        thread: 1,
        review: ReviewId(9),
        workspace_id: "work".into(),
        pull: "https://forge.example/team/repo/pulls/4".parse().unwrap(),
        forge: super::super::records::ForgeThread::Found {
            comment: CommentId::new(10),
        },
        carried: vec![1],
        imported: Vec::new(),
        resolved,
    }
}

fn finding() -> Thread {
    crate::stand_in::finding(1, "src/a.rs", Severity::Blocker, "It breaks.")
}

fn comment(id: u64, author: &str, resolver: Option<&str>) -> ReviewComment {
    ReviewComment {
        id: CommentId::new(id),
        post: None,
        thread: CommentId::new(10),
        author: author.into(),
        created_at: String::new(),
        path: "src/a.rs".into(),
        line: Some(7),
        body: format!("comment {id}"),
        resolved: Some(resolver.is_some()),
        resolver: resolver.map(str::to_owned),
        reactions: Vec::new(),
    }
}

fn settled(mut finding: Thread) -> Thread {
    finding.resolution = Some(Resolution {
        outcome: Outcome::Fixed,
        by: Sender::Space,
        by_space: None,
        resolved_at: UnixTime::from_seconds(2),
    });
    finding
}

#[test]
fn people_s_new_comments_land_in_the_finding_and_shoal_s_own_stay_out() {
    let comments = [
        comment(10, AGENT, None),
        comment(12, "ann", None),
        comment(11, "Shoal-Bot", None),
        comment(13, "bob", None),
    ];
    let mut link = link(false);
    link.imported.push(CommentId::new(13));
    let all: Vec<&ReviewComment> = comments.iter().collect();
    let steps = decide((&link, CommentId::new(10)), &finding(), &all, (AGENT, true));
    let imported: Vec<u64> = steps
        .imports
        .iter()
        .map(|import| import.comment.get())
        .collect();
    assert_eq!(imported, [12]);
    assert!(
        steps.imports[0].text.starts_with("**ann** on the forge"),
        "{:?}",
        steps.imports
    );
    assert_eq!(steps.replies, []);
    assert_eq!(steps.settle, None);
}

#[test]
fn the_finding_s_posts_the_forge_lacks_go_there_naming_who_posted() {
    let mut finding = finding();
    let mut post = finding.posts[0].clone();
    (post.number, post.post.text) = (2, "Fixed in the next commit.".into());
    finding.posts.push(post);
    let steps = decide(
        (&link(false), CommentId::new(10)),
        &finding,
        &[],
        (AGENT, true),
    );
    assert_eq!(
        steps.replies,
        [(2, "**Shoal**: Fixed in the next commit.".to_owned())]
    );
}

#[test]
fn a_resolve_on_the_forge_dismisses_the_finding_unless_shoal_made_it() {
    let by_ann = [comment(10, AGENT, Some("ann"))];
    let all: Vec<&ReviewComment> = by_ann.iter().collect();
    let steps = decide(
        (&link(false), CommentId::new(10)),
        &finding(),
        &all,
        (AGENT, false),
    );
    let dismissed = Settle::Dismiss { by: "ann".into() };
    assert_eq!(steps.settle, Some(dismissed));

    let by_shoal = [comment(10, AGENT, Some(AGENT))];
    let all: Vec<&ReviewComment> = by_shoal.iter().collect();
    assert_eq!(
        decide(
            (&link(false), CommentId::new(10)),
            &finding(),
            &all,
            (AGENT, false)
        )
        .settle,
        None
    );
}

#[test]
fn a_settled_finding_resolves_its_thread_where_the_forge_resolves_them() {
    let open = [comment(10, AGENT, None)];
    let all: Vec<&ReviewComment> = open.iter().collect();
    let settled = settled(finding());
    let steps = decide(
        (&link(false), CommentId::new(10)),
        &settled,
        &all,
        (AGENT, true),
    );
    assert_eq!(steps.settle, Some(Settle::Resolve(true)));
    assert_eq!(
        decide(
            (&link(false), CommentId::new(10)),
            &settled,
            &all,
            (AGENT, false)
        )
        .settle,
        None
    );
}

#[test]
fn a_reopen_on_either_side_reaches_the_other() {
    let resolved = [comment(10, AGENT, Some("ann"))];
    let all: Vec<&ReviewComment> = resolved.iter().collect();
    let steps = decide(
        (&link(true), CommentId::new(10)),
        &finding(),
        &all,
        (AGENT, true),
    );
    assert_eq!(steps.settle, Some(Settle::Resolve(false)));

    let open = [comment(10, AGENT, None)];
    let all: Vec<&ReviewComment> = open.iter().collect();
    let steps = decide(
        (&link(true), CommentId::new(10)),
        &settled(finding()),
        &all,
        (AGENT, true),
    );
    assert_eq!(steps.settle, Some(Settle::Reopen));
}

#[test]
fn a_change_neither_side_acts_on_is_recorded() {
    let resolved = [comment(10, AGENT, Some("ann"))];
    let all: Vec<&ReviewComment> = resolved.iter().collect();
    let steps = decide(
        (&link(false), CommentId::new(10)),
        &settled(finding()),
        &all,
        (AGENT, true),
    );
    assert_eq!(steps.settle, Some(Settle::Record(true)));
    let steps = decide(
        (&link(true), CommentId::new(10)),
        &settled(finding()),
        &all,
        (AGENT, true),
    );
    assert_eq!(steps, Steps::default());
}

#[test]
fn a_settled_finding_s_new_comments_wait_unless_the_forge_reopened_it() {
    let reply = [comment(10, AGENT, None), comment(12, "ann", None)];
    let all: Vec<&ReviewComment> = reply.iter().collect();
    let settled = settled(finding());
    let first = (&link(false), CommentId::new(10));
    let steps = decide(first, &settled, &all, (AGENT, false));
    assert_eq!(steps.imports, []);

    let reopened = (&link(true), CommentId::new(10));
    let steps = decide(reopened, &settled, &all, (AGENT, true));
    assert_eq!(steps.settle, Some(Settle::Reopen));
    assert_eq!(steps.imports.len(), 1);
}

#[test]
fn a_forge_comment_becomes_text_a_post_takes() {
    let mut long = comment(12, "ann", None);
    long.body = format!("a\r\nb\tc{}", "x".repeat(MAX_POST_LEN));
    let comments = [comment(10, AGENT, None), long];
    let all: Vec<&ReviewComment> = comments.iter().collect();
    let steps = decide(
        (&link(false), CommentId::new(10)),
        &finding(),
        &all,
        (AGENT, true),
    );
    let text = &steps.imports[0].text;
    assert!(text.len() <= MAX_POST_LEN, "{}", text.len());
    assert!(text.contains("a\nb c"), "{text}");
    assert!(!text.chars().any(|c| c.is_control() && c != '\n'), "{text}");
}
