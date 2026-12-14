use shoal_protocol::{model::Space, state::WorkspaceState};

use super::{Action, Role, sidebar::title};
use crate::{Model, Msg, model::Removing};

/// The removal the user is asked to confirm.
#[derive(Debug, Clone)]
pub struct RemovalView {
    pub title: String,
    pub losses: Vec<String>,
    /// Git's status lines of the files the removal deletes.
    pub changed_files: Vec<String>,
    /// None until the daemon has said what the removal takes.
    pub confirm: Option<Action>,
    pub cancel: Action,
}

/// What asks to remove `space`, unless its removal is on its way.
pub(crate) fn offered(model: &Model, space: &Space) -> Option<Action> {
    let removing = (space.worktree()).is_some_and(|tree| tree.state == WorkspaceState::Removing);
    (!removing && !model.writes.removes(&space.id)).then(|| {
        Action::with_role(
            "Remove",
            Msg::RemoveSpace(space.id.clone()),
            Role::Destructive,
        )
    })
}

pub(crate) fn removal(model: &Model) -> Option<RemovalView> {
    let removing = model.ui.removal.as_ref()?;
    let record = model.replica.space(removing.space())?;
    let checked = match removing {
        Removing::Checking(_) => None,
        Removing::Confirming(removal) => Some(removal),
    };
    Some(RemovalView {
        title: format!(
            "Remove #{} {}?",
            record.space.number.get(),
            title(model, record)
        ),
        losses: checked
            .map(|removal| removal.losses.clone())
            .unwrap_or_default(),
        changed_files: (checked.map(|removal| removal.changed_files.clone())).unwrap_or_default(),
        confirm: checked
            .map(|_| Action::with_role("Remove", Msg::ConfirmRemoval, Role::Destructive)),
        cancel: Action::new("Cancel", Msg::CancelRemoval),
    })
}
