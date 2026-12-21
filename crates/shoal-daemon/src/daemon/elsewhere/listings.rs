use anyhow::{Context as _, Result, ensure};
use shoal_protocol::{
    hub::Location,
    protocol::{
        ContainerMethod, Forwarding, Operation, PortMethod, ResourceMethod, SimulatorMethod,
        SpaceMethod,
    },
};

use super::{Elsewhere, Manager, Routed, Routing};

pub(super) async fn route(
    manager: &Manager,
    routing: &Routing<'_>,
    operation: &Operation,
    location: &Location,
) -> Routed {
    match listing(manager, routing, operation, location).await {
        Ok(None) => Routed::NoMachine,
        Ok(Some(answer)) => Routed::Elsewhere(Ok(answer)),
        Err(error) => Routed::Elsewhere(Err(error)),
    }
}

async fn listing(
    manager: &Manager,
    routing: &Routing<'_>,
    operation: &Operation,
    location: &Location,
) -> Result<Option<Elsewhere>> {
    ensure!(
        supported(operation),
        "this request cannot select a machine for a listing"
    );
    let Location::Other(machine) = location else {
        return Ok(None);
    };
    let caller = routing
        .caller(manager)
        .await?
        .context("expired or unknown workspace scope")?;
    let method = serde_json::from_value(routing.method.clone())?;
    let answer = manager.hub.read_listing(manager, machine, method, &caller);
    Ok(Some(answer.await.with_context(|| {
        format!("read listing on machine {machine}")
    })?))
}

fn supported(operation: &Operation) -> bool {
    matches!(
        operation,
        Operation::Space(
            SpaceMethod::ListSpaces { .. }
                | SpaceMethod::SpaceLog { space: None, .. }
                | SpaceMethod::WorktreeSetup { .. }
        ) | Operation::Port(PortMethod::PortOverview { .. })
            | Operation::Resource(ResourceMethod::ResourceOverview { .. })
            | Operation::Simulator(SimulatorMethod::SimOverview { workspace: Some(_) })
            | Operation::Container(ContainerMethod::ContainerOverview { workspace: Some(_) })
    ) || matches!(operation, Operation::Subscription(method) if method.forwarding() == Forwarding::Streamed)
}
