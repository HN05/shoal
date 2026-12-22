//! The public methods, by subject. Each parameters type declares its
//! method and calls the `shoal-client` operation it names.
use crate::declaration::Visit;

pub mod agents;
pub mod alerts;
pub mod approvals;
pub mod assignments;
pub mod edits;
pub mod items;
mod links;
pub mod progress;
mod selectors;
pub mod sleep;
pub mod spaces;
pub mod subscriptions;
pub mod threads;

/// Walk every public method, `shoal/initialize` first.
pub fn each(visit: &mut impl Visit) {
    visit.declared::<crate::lifecycle::Initialize>();
    visit.method::<spaces::List>();
    visit.method::<spaces::Status>();
    visit.method::<spaces::Resolve>();
    visit.method::<spaces::ResolveSet>();
    visit.method::<spaces::ResolveCurrent>();
    visit.method::<agents::List>();
    visit.method::<agents::Interrupt>();
    visit.method::<threads::List>();
    visit.method::<threads::Inbox>();
    visit.method::<threads::Show>();
    visit.method::<threads::Open>();
    visit.method::<threads::Post>();
    visit.method::<threads::Resolve>();
    visit.method::<threads::AwaitPost>();
    visit.method::<threads::roles::Reopen>();
    visit.method::<threads::roles::Forward>();
    visit.method::<threads::roles::Invite>();
    visit.method::<threads::following::Link>();
    visit.method::<threads::following::Unlink>();
    visit.method::<threads::switching::Switch>();
    visit.method::<threads::switching::Current>();
    visit.method::<threads::switching::AddEdits>();
    visit.method::<threads::switching::RemoveEdits>();
    visit.method::<edits::List>();
    visit.method::<edits::Diffs>();
    visit.method::<edits::Claim>();
    visit.method::<edits::Unclaim>();
    visit.method::<approvals::List>();
    visit.method::<approvals::Show>();
    visit.method::<approvals::Approve>();
    visit.method::<approvals::Deny>();
    visit.method::<approvals::Escalate>();
    visit.method::<approvals::Withdraw>();
    visit.method::<alerts::List>();
    visit.method::<alerts::SendAlert>();
    visit.method::<alerts::Clear>();
    visit.method::<alerts::Withdraw>();
    visit.method::<progress::Show>();
    visit.method::<progress::SetStatus>();
    visit.method::<progress::SetSteps>();
    visit.method::<progress::AddBlocker>();
    visit.method::<progress::RemoveBlocker>();
    visit.method::<assignments::Done>();
    visit.method::<assignments::UndoDone>();
    visit.method::<assignments::Ready>();
    visit.method::<assignments::Unready>();
    visit.method::<items::Link>();
    visit.method::<items::Unlink>();
    visit.method::<sleep::Set>();
    visit.method::<subscriptions::Subscribe>();
    visit.method::<subscriptions::Unsubscribe>();
}

#[cfg(test)]
mod tests;
