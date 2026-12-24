//! Every request routed to the handler of its domain.
// Every arm names its variants, so each classifier decides a new request
// method or policy variant.
#![deny(clippy::wildcard_enum_match_arm)]
pub(super) mod acting;
mod agents;
mod alerts;
mod approvals;
mod apps;
mod assignments;
mod branches;
mod chats;
mod ci;
mod config;
mod containers;
mod conversions;
pub(super) mod daemon;
mod demos;
mod devices;
mod diffs;
mod edits;
mod executions;
mod files;
mod forwarded;
mod hub;
mod influences;
mod items;
mod label_context;
mod launches;
mod machines;
mod merging;
pub(in crate::daemon) mod operations;
pub(in crate::daemon) mod overviews;
mod permissions;
mod places;
mod ports;
mod queue;
mod recovery;
mod removal;
pub(in crate::daemon) mod repositories;
mod resources;
pub(in crate::daemon) mod reviews;
mod secrets;
mod simulators;
mod skills;
pub(super) mod spaces;
mod subscriptions;
mod threads;
mod triggers;
pub(in crate::daemon) mod watches;
mod workspaces;
use anyhow::Result;
use shoal_protocol::scope_tokens::ScopeToken;

use super::{Server, answer::Answer, scope::Caller, target_checks::Checked};
use crate::protocol::Operation;
use influences::Influencing as _;

/// Answer a request from `caller`, whose scope token is `scope`; one
/// another machine forwarded here names this machine as keeping the
/// attached files and alerts it lists.
pub(super) async fn operation(
    server: &Server,
    operation: Operation,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    // Looked up first, so a request that ran is never reported failed.
    let machine = forwarded::answering_machine(&server.manager, scope).await?;
    // Without boxing, each wrapper reserves space for the larger future
    // even on local requests. Nested removal then overflows the debug stack.
    let answer = Box::pin(handle(server, operation, caller, scope)).await?;
    Ok(match machine {
        Some(machine) => Box::pin(forwarded::answer(&server.manager, answer, machine)).await,
        None => answer,
    })
}

/// Refuse `caller` what `operation` asks of a space this machine does not
/// have where this machine checks it before the hub routes it, as no other
/// machine can.
pub(super) async fn checked_before_routing(
    manager: &super::Manager,
    caller: &Caller,
    operation: &Operation,
) -> Result<()> {
    let Operation::Queue(method) = operation else {
        return Ok(());
    };
    queue::checked_before_routing(manager, caller, method).await
}

/// Refuse a request whose space fails the check its kind declares, record
/// what it influences, then forward it to its domain's handler.
pub(super) async fn handle(
    server: &Server,
    operation: Operation,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    let check = (operation.target_check(), operation.target());
    (server.manager.spaces)
        .check_target(&*server.manager, check.0, check.1, caller)
        .await?;
    if let Some(influenced) = operation.influence() {
        let from = influenced.from.cloned();
        let acting = acting::acting(&server.manager, caller, from).await?;
        let space = influenced.space;
        (server.manager.reviews)
            .record_influence(&*server.manager, &acting, space, influenced.kind)
            .await?;
    }
    match operation {
        Operation::Daemon(method) => daemon::handle(server, method, caller).await,
        Operation::Repository(method) => {
            repositories::handle(&server.manager, method, caller).await
        }
        Operation::Workspace(method) => {
            workspaces::handle(&server.manager, method, caller, scope).await
        }
        Operation::Space(method) => spaces::handle(&server.manager, method, caller, scope).await,
        Operation::Place(method) => places::handle(&server.manager, method).await,
        Operation::Permission(method) => permissions::handle(&server.manager, method, caller).await,
        Operation::Config(method) => config::handle(&server.manager, method, caller).await,
        Operation::Diff(method) => diffs::handle(&server.manager, method, caller, scope).await,
        Operation::Merging(method) => merging::handle(&server.manager, method, caller).await,
        Operation::Removal(method) => removal::handle(&server.manager, method, caller, scope).await,
        Operation::Recovery(method) => recovery::handle(&server.manager, method, caller).await,
        Operation::Execution(method) => executions::handle(&server.manager, method, caller).await,
        Operation::Assignment(method) => assignments::handle(&server.manager, method, caller).await,
        Operation::Agent(method) => agents::handle(&server.manager, method, caller).await,
        Operation::Chat(method) => chats::handle(&server.manager, method, caller).await,
        Operation::Conversion(method) => conversions::handle(&server.manager, method, caller).await,
        Operation::Launch(method) => launches::handle(&server.manager, method, caller, scope).await,
        Operation::Queue(method) => queue::handle(&server.manager, method, caller).await,
        Operation::Overview(method) => overviews::handle(&server.manager, method, caller).await,
        Operation::Demo(method) => demos::handle(&server.manager, method, caller, scope).await,
        Operation::File(method) => files::handle(&server.manager, method, caller).await,
        Operation::Item(method) => items::handle(&server.manager, method, caller).await,
        Operation::Ci(method) => ci::handle(&server.manager, method, caller).await,
        Operation::Branch(method) => branches::handle(&server.manager, method, caller).await,
        Operation::Alert(method) => alerts::handle(&server.manager, method, caller).await,
        Operation::Operations(method) => {
            operations::handle(&server.manager, method, caller, scope).await
        }
        Operation::Thread(method) => threads::handle(&server.manager, method, caller).await,
        Operation::Edit(method) => edits::handle(&server.manager, method, caller).await,
        Operation::Review(method) => reviews::handle(&server.manager, method, caller, scope).await,
        Operation::Approval(method) => approvals::handle(&server.manager, method, caller).await,
        Operation::Port(method) => ports::handle(&server.manager, method, caller).await,
        Operation::Secret(method) => secrets::handle(&server.manager, method, caller).await,
        Operation::Resource(method) => resources::handle(&server.manager, method, caller).await,
        Operation::Simulator(method) => simulators::handle(&server.manager, method, caller).await,
        Operation::Container(method) => containers::handle(&server.manager, method, caller).await,
        Operation::Subscription(method) => {
            subscriptions::handle(&server.manager, method, caller, scope).await
        }
        Operation::Trigger(method) => triggers::handle(&server.manager, method, caller).await,
        Operation::Watch(method) => watches::handle(&server.manager, method, caller).await,
        Operation::Hub(method) => hub::handle(&server.manager, method, caller).await,
        Operation::App(method) => apps::handle(&server.manager, method, caller, scope).await,
        Operation::Machine(method) => machines::handle(&server.manager, method, caller).await,
        Operation::Device(method) => devices::handle(&server.manager, method, caller).await,
    }
}
