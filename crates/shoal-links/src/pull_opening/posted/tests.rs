use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use shoal_forge::test_support::{Server, agent_on, repo_on};
use shoal_forge_types::backends::ForgeKind;
use shoal_forge_types::items::action::Edit;

use super::*;
use crate::pull_opening::tests::Started;

const PULL: &str = r#"{"number":9,"title":"Fix","state":"open","labels":[{"name":"bug"}],
    "assignees":[],"head":{"ref":"topic","sha":"abc"},"base":{"ref":"main","sha":"base"}}"#;

fn labeled() -> NewPull {
    NewPull {
        title: "Fix".into(),
        body: "Body".into(),
        head: "topic".parse().unwrap(),
        head_repository: None,
        base: "main".parse().unwrap(),
        draft: false,
        labels: vec!["bug".into()],
        reviewers: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        attachments: Vec::new(),
    }
}

#[tokio::test]
async fn a_posted_pr_keeps_its_finishing_edit_until_the_forge_takes_it() {
    let refuses_labels = Arc::new(AtomicBool::new(true));
    let refusing = refuses_labels.clone();
    let server = Server::start(move |request| match request.line.as_str() {
        "POST /api/v3/repos/team/repo/pulls" => (201, Vec::new(), r#"{"number":9}"#.into()),
        "PUT /api/v3/repos/team/repo/issues/9/labels" if refusing.load(Ordering::SeqCst) => {
            (500, Vec::new(), "down".into())
        }
        _ => (200, Vec::new(), PULL.into()),
    });
    let (forge, account) = (
        repo_on(&server, ForgeKind::GitHub, "team/repo"),
        agent_on(&server, "agent"),
    );
    let run = Started::begin().await;
    let (links, workspace, id) = (&run.fixture.links, &run.workspace, run.id);

    let cut_off = (links.create_pull(&forge, &account, &labeled(), Some(id))).await;
    let cut_off = cut_off.unwrap();
    assert!(cut_off.unfinished.is_some(), "{:?}", server.received());
    let carried = |workspace: &SpaceId| links.carried_opening(Some(id), workspace).unwrap();
    assert_eq!(carried(&SpaceId::generate()), (None, None));
    let (_, Some(posted)) = carried(&workspace.id) else {
        panic!("the opening keeps the PR it posted");
    };
    let unfinished = Edit {
        add_labels: vec!["bug".into()],
        ..Edit::default()
    };
    assert_eq!((posted.number, &posted.unfinished), (9, &Some(unfinished)));

    refuses_labels.store(false, Ordering::SeqCst);
    let finished = (links.finish_posted_pull(&forge, &account, id, cut_off.item, posted)).await;
    assert_eq!(finished.unfinished, None);
    let (_, posted) = carried(&workspace.id);
    assert_eq!(posted.unwrap().unfinished, None);
    let received = server.received();
    let lines = || received.iter().map(|request| request.line.as_str());
    let posts = lines().filter(|line| *line == "POST /api/v3/repos/team/repo/pulls");
    assert_eq!(posts.count(), 1, "{:?}", lines().collect::<Vec<_>>());
    let labels = lines().filter(|line| line.ends_with("/issues/9/labels"));
    assert_eq!(labels.count(), 2, "{:?}", lines().collect::<Vec<_>>());
}
