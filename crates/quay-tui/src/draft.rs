//! Which field of a new thread's draft the keys go to.
use quay_core::views::{
    Action,
    thread::{Chooser, DraftView},
};

use crate::shell::DraftField;

/// The fields `view` offers in the order tab visits them: the item it
/// starts on, a branch only where its start names one, and a chooser only
/// where it has another option to choose.
pub fn fields(view: &DraftView) -> Vec<DraftField> {
    let chooses = |field| chooser(view, field).is_some_and(|chooser| chooser.next().is_some());
    let offered = [
        (DraftField::Task, true),
        (DraftField::Item, detach(view).is_some()),
        (DraftField::Branch, view.takes_branch),
        (DraftField::Mode, chooses(DraftField::Mode)),
        (DraftField::Agent, chooses(DraftField::Agent)),
    ];
    (offered.into_iter())
        .filter_map(|(field, offered)| offered.then_some(field))
        .collect()
}

/// The field the keys go to: `field` while `view` offers it, else the
/// task, as once the mode chosen takes no branch.
pub fn shown(view: &DraftView, field: DraftField) -> DraftField {
    match fields(view).contains(&field) {
        true => field,
        false => DraftField::Task,
    }
}

/// The field tab goes to from `field`, the first after the last.
pub fn after(view: &DraftView, field: DraftField) -> DraftField {
    let fields = fields(view);
    let at = fields.iter().position(|offered| *offered == field);
    fields[at.map_or(0, |at| (at + 1) % fields.len())]
}

/// What `field` chooses among, for the fields that choose.
pub fn chooser(view: &DraftView, field: DraftField) -> Option<&Chooser> {
    match field {
        DraftField::Mode => view.mode.as_ref(),
        DraftField::Agent => view.agent.as_ref(),
        DraftField::Task | DraftField::Item | DraftField::Branch => None,
    }
}

/// What takes the item `view` starts on off the draft, while it has one.
pub fn detach(view: &DraftView) -> Option<&Action> {
    view.item.as_ref()?.detach.as_ref()
}

#[cfg(test)]
mod tests;
