use crate::cli::{
    args::{
        lease_paths::LeaseArg,
        resources::{HistoryKind, LeaseKind, LeasesArgs, ResourcesCommand},
    },
    commands::{catalog, containers, leases, ports, resources, simulators},
    ui::Acting,
};

pub(super) fn acting(command: &ResourcesCommand) -> Option<Acting> {
    Some(match command {
        ResourcesCommand::Acquire(args) => match &args.lease {
            LeaseArg::Thread(_) => return None,
            LeaseArg::Leases(path) => leases::acquiring(path.named.kind()),
        },
        ResourcesCommand::Release(args) => match &args.lease {
            Some(LeaseArg::Thread(_)) => return None,
            Some(LeaseArg::Leases(path)) => leases::releasing(path.named.kind()),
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
