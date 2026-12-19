//! The public methods, by subject. Each parameters type declares its
//! method and calls the `shoal-client` operation it names.
use crate::declaration::Visit;

pub mod agents;
pub mod approvals;
pub mod edits;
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
    visit.method::<edits::List>();
    visit.method::<approvals::List>();
    visit.method::<subscriptions::Subscribe>();
    visit.method::<subscriptions::Unsubscribe>();
}

#[cfg(test)]
mod tests;
