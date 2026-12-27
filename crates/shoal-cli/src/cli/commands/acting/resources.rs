use crate::cli::{
    args::resources::{
        AcquireKind, HistoryKind, LeaseKind, LeasesArgs, ReleaseKind, ResourcesCommand,
    },
    commands::{catalog, containers, leases, ports, resources, simulators},
    ui::Acting,
};

pub(super) fn acting(command: &ResourcesCommand) -> Option<Acting> {
    Some(match command {
        ResourcesCommand::Acquire { kind, .. } => match kind {
            AcquireKind::Hold(_) => return None,
            AcquireKind::Lease(lease) => leases::acquiring(lease),
        },
        ResourcesCommand::Release { kind, .. } => match kind {
            Some(ReleaseKind::Hold(_)) => return None,
            Some(ReleaseKind::Lease(lease)) => leases::releasing(Some(lease)),
            None => leases::releasing(None),
        },
        ResourcesCommand::Leases(LeasesArgs { kind, .. }) => match kind {
            Some(LeaseKind::Port) | None => ports::listing(),
            Some(LeaseKind::Sim) => simulators::listing(),
            Some(LeaseKind::Containers) => containers::listing(),
            Some(LeaseKind::Resource | LeaseKind::Repo) => resources::listing(),
        },
        ResourcesCommand::Catalog(_) => catalog::reading(),
        ResourcesCommand::History {
            kind: HistoryKind::Sim(_),
        } => simulators::listing(),
    })
}
