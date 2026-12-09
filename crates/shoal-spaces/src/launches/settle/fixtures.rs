//! What the tests of settling's steps share.
use shoal_protocol::launches::settling::{Answers, Dialogue, OpenChoice, PickedSource, Starts};

use super::step::Step;
use crate::config::modes::{ModeShape, ModeShapes, Weight};
use crate::model::Repository;

pub(super) fn creating() -> Dialogue {
    Dialogue {
        answers: Answers::Picks,
        starts: Starts::Workspace,
        source: Some(PickedSource::NewBranch),
        ..Dialogue::default()
    }
}

fn shape(worktree: bool, repository: bool) -> ModeShape {
    ModeShape {
        worktree,
        branch: true,
        repository,
        weight: Weight::Heavy,
        label: None,
    }
}

/// The worker and a hotfix mode start workspaces, chat and plan chats, and
/// master a chat without a repository.
pub(super) fn modes() -> ModeShapes {
    [
        ("chat", shape(false, true)),
        ("hotfix", shape(true, true)),
        ("master", shape(false, false)),
        ("plan", shape(false, true)),
        ("worker", shape(true, true)),
    ]
    .into_iter()
    .map(|(name, shape)| (name.to_owned(), shape))
    .collect()
}

pub(super) fn open<T: std::fmt::Debug>(step: Step<T>) -> OpenChoice {
    match step {
        Step::Open(open) => open,
        Step::Settled(settled) => panic!("settled {settled:?}"),
    }
}

/// A repository this machine registers, checked out under `/work`.
pub(super) fn repository(id: &str) -> Repository {
    Repository {
        id: id.into(),
        number: 1.into(),
        path: format!("/work/{id}").into(),
        source: format!("/work/{id}"),
        last_used: 0,
        name: None,
        workspaces_dir: "/tmp/shoal/repo".into(),
        contribution: false,
        shared_url: None,
    }
}
