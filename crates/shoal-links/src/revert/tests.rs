use shoal_forge_types::items::attach::Attachment;
use shoal_forge_types::items::create::PullOptions;
use shoal_forge_types::items::item::{Item, ItemState, Opened};
use shoal_forge_types::items::link::ItemKind;
use shoal_forge_types::items::revert::MergeFacts;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::OpenOutcome;

use super::record::{GitRevert, RevertRecord};

/// A revert the forge makes; one with Git before its workspace exists,
/// attaching a file; one with Git whose PR opened, which a restarted
/// daemon resumed for an agent's space; and one with Git that a failure
/// and a cancel undo.
pub(crate) fn samples() -> Vec<RevertRecord> {
    let forge = forge_revert();
    let attaching = RevertRecord {
        options: PullOptions {
            title: Some("Revert \"Fix\"".to_owned()),
            body: Some("![Before](</state/reverts/1/shot.png>)".to_owned()),
            attachments: vec![Attachment {
                path: "/state/reverts/1/shot.png".into(),
                alt: Some("Before".to_owned()),
            }],
            ..PullOptions::default()
        },
        files: Some("/state/reverts/1".into()),
        worker: Some("worker-1".to_owned()),
        ..git_revert()
    };
    let opened = RevertRecord {
        scope: SpaceId::from("agent"),
        workspace: Some(SpaceId::from("revert-4")),
        start: Some("0123456789abcdef0123456789abcdef01234567".into()),
        opened: Some("https://forge.example/team/repo/pulls/9".to_owned()),
        resumed: true,
        ..git_revert()
    };
    let undoing = RevertRecord {
        workspace: Some(SpaceId::from("revert-4")),
        failure: Some("setup failed".to_owned()),
        cancelled: true,
        ..git_revert()
    };
    vec![forge, attaching, opened, undoing]
}

/// The revert of PR 4 that the forge makes, asked for by the user from
/// the space `work`.
pub(crate) fn forge_revert() -> RevertRecord {
    RevertRecord {
        pr: "https://forge.example/team/repo/pulls/4".parse().unwrap(),
        from: SpaceId::from("work"),
        scope: SpaceId::root(),
        options: PullOptions::default(),
        files: None,
        git: None,
        workspace: None,
        start: None,
        worker: None,
        opened: None,
        failure: None,
        cancelled: false,
        resumed: false,
    }
}

/// [`forge_revert`] made with Git.
pub(crate) fn git_revert() -> RevertRecord {
    RevertRecord {
        options: PullOptions {
            title: Some("Revert \"Fix\"".to_owned()),
            body: Some("Reverts #4".to_owned()),
            base: Some("main".into()),
            ..PullOptions::default()
        },
        git: Some(GitRevert {
            id: SpaceId::from("revert-4"),
            name: "revert-4".to_owned(),
            base: "main".into(),
            message: "Revert \"Fix\"\n\nThis reverts https://forge.example/team/repo/pulls/4."
                .to_owned(),
            merged: merged(),
        }),
        ..forge_revert()
    }
}

/// What PR 4's merge commit left.
fn merged() -> MergeFacts {
    MergeFacts {
        merge_commit: "1111111111111111111111111111111111111111".into(),
        head: "2222222222222222222222222222222222222222".into(),
        commits: vec!["2222222222222222222222222222222222222222".into()],
        head_ref: Some("refs/pull/4/head".to_owned()),
    }
}

pub(crate) fn opened() -> OpenOutcome {
    OpenOutcome::Opened(Box::new(Opened {
        item: Item {
            kind: ItemKind::Pr,
            number: 9,
            url: "https://forge.example/team/repo/pulls/9".parse().unwrap(),
            title: "Revert \"Fix\"".to_owned(),
            state: ItemState::Open,
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            pr: None,
        },
        created: true,
        linked: true,
        warnings: Vec::new(),
        blockers: Vec::new(),
    }))
}
