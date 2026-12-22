//! Leases a space holds: ports, resource permits, simulators, containers,
//! secrets and holds against cleanup. An acquisition that waits for an
//! approval fails with `approval_pending` and the request; one that waits
//! for capacity fails with `busy`, and asking again with `queue` keeps its
//! place.
use shoal_client::leases::Acquisition;
use shoal_protocol::approvals::{ApprovalRequest, Undecided};

use crate::failures::{Refused, SessionCode};

pub mod containers;
pub mod holds;
pub mod ports;
pub mod resources;
pub mod secrets;
pub mod simulators;

/// The lease `acquisition` gave, else the failure it waits on.
pub(crate) fn acquired<T>(acquisition: Acquisition<T>) -> anyhow::Result<T> {
    match acquisition {
        Acquisition::Acquired(lease) => Ok(lease),
        Acquisition::Busy(message) => Err(Refused {
            code: SessionCode::Busy,
            message,
        }
        .into()),
        Acquisition::ApprovalPending(request) | Acquisition::ApprovalDenied(request) => {
            Err(undecided(request))
        }
    }
}

pub(crate) fn undecided(request: Box<ApprovalRequest>) -> anyhow::Error {
    Undecided(request).into()
}

fn default_name() -> String {
    "default".to_owned()
}
