//! Cooperative TCP port reservations owned by a worktree.
pub use crate::model::PortRequest;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::Connection;
use rusqlite::params;
use rustix::io::Errno;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use shoal_store::Write;
use std::{
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    ops::RangeInclusive,
};

use crate::{
    Leases,
    allocation::Allocation,
    callers::{Caller, Requester},
    config::{Ports, repo::ConflictPolicy},
    daemon::{Daemon, Records},
    env,
    model::{PortCatalog, PortOverview, PortReservation, PortSuggestion},
    protocol::Body,
    store, validate,
};
use shoal_daemon_base::approval_requests::ApprovalRequestExt;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::{ApprovalRequest, PortSpecification, Specification, Target};
use shoal_protocol::space_names::SpaceSelector;

mod selection;
#[cfg(test)]
mod tests;

use selection::first_available;

pub enum Acquisition {
    Allocation(Allocation<PortReservation>),
    /// The preferred port is taken and policy asks the caller to confirm.
    Suggested(PortSuggestion),
}

impl Acquisition {
    /// The reply to a port acquisition.
    pub fn into_body(self) -> Body {
        match self {
            Self::Allocation(allocation) => allocation.into_body(Body::Port),
            Self::Suggested(suggestion) => Body::PortSuggestion(suggestion),
        }
    }
}

/// Probe the port on both wildcard addresses without SO_REUSEADDR: a standard
/// TcpListener enables it and can miss a loopback listener on macOS.
fn available(port: u16) -> Result<bool> {
    for address in [
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
        SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
    ] {
        let probe = || -> io::Result<()> {
            let domain = if address.is_ipv4() {
                socket2::Domain::IPV4
            } else {
                socket2::Domain::IPV6
            };
            let socket =
                socket2::Socket::new(domain, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
            if address.is_ipv6() {
                socket.set_only_v6(true)?;
            }
            socket.bind(&address.into())?;
            socket.listen(1)?;
            Ok(())
        };
        match probe() {
            Ok(()) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
                ) =>
            {
                return Ok(false);
            }
            Err(error)
                if address.is_ipv6()
                    && (matches!(
                        error.kind(),
                        io::ErrorKind::AddrNotAvailable | io::ErrorKind::Unsupported
                    ) || Errno::from_io_error(&error) == Some(Errno::AFNOSUPPORT)) => {}
            Err(error) => return Err(error).context("probe TCP port"),
        }
    }
    // The sockets are released so applications can bind their allocated ports.
    Ok(true)
}

/// `SHOAL_PORT_<NAME>`, the variable a reservation exports unless overridden.
fn default_env_var(name: &str) -> String {
    format!(
        "{}{}",
        env::PORT_PREFIX,
        name.replace('-', "_").to_ascii_uppercase()
    )
}

fn validate_env_var(env_var: &str, default: &str) -> Result<()> {
    ensure!(
        !env_var.is_empty()
            && (env_var.as_bytes()[0].is_ascii_uppercase() || env_var.starts_with('_'))
            && env_var
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_'),
        "invalid port environment variable"
    );
    ensure!(
        !env::PROTECTED.contains(&env_var)
            && (!env_var.starts_with(env::PREFIX) || env_var == default),
        "port environment variable conflicts with the execution environment"
    );
    Ok(())
}

impl Leases {
    pub async fn acquire_port(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: String,
        request: PortRequest,
        caller: &Caller,
    ) -> Result<Acquisition> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let ports = (self.settings(daemon, &workspace).await?)
            .into_settings()
            .ports;
        let claim = PortClaim::resolve(workspace.id.clone(), name, request, ports, caller)?;
        daemon.spaces().touch(&workspace.id).await;
        let records = self.records.clone();
        let (outcome, conflict) = (self.store)
            .write(move |tx| claim_port(tx, &*records, claim))
            .await?;
        let space = (&workspace.name, &workspace.id);
        if let Some(conflict) = conflict {
            let kind = AlertKind::PortConflict;
            self.notify(daemon, space, kind, conflict).await;
        }
        if let Acquisition::Allocation(allocation) = &outcome {
            self.notify_allocation(daemon, space, allocation, "").await;
        }
        Ok(outcome)
    }

    pub async fn port_overview(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<PortOverview> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let reserved = self.reserved_ports(Some(&workspace.id)).await?;
        Ok(PortOverview {
            workspace,
            reserved,
        })
    }

    pub async fn port_catalog(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<PortCatalog> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let ports = (self.settings(daemon, &workspace).await?)
            .into_settings()
            .ports;
        Ok(PortCatalog {
            workspace,
            start: ports.start,
            end: ports.end,
            on_conflict: ports.on_conflict,
            configured: ports.definitions,
        })
    }

    /// The ports the space `space` reserved, or every space's for `None`.
    /// Only a workspace reserves any, so a chat has none.
    pub async fn reserved_ports(&self, space: Option<&SpaceId>) -> Result<Vec<PortReservation>> {
        let space = space.cloned();
        self.store
            .read(move |db| store::ports(db, space.as_ref()))
            .await
    }

    pub async fn release_port(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: String,
    ) -> Result<()> {
        let workspace = daemon.spaces().workspace(selector).await?;
        daemon.spaces().touch(&workspace.id).await;
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                store::require_ready(tx, &workspace.id)?;
                let target = Target::Port(name.clone());
                let released =
                    records
                        .approvals()
                        .release_approval(tx, &workspace.id, &target, &name)?;
                ensure!(
                    tx.execute(
                        "DELETE FROM ports WHERE workspace_id=?1 AND name=?2",
                        params![workspace.id, name]
                    )? == 1
                        || released,
                    "unknown port reservation or approval request"
                );
                Ok(())
            })
            .await
    }
}

/// A named port request resolved against the repository's port settings:
/// caller overrides win over the port's definition, then the range defaults.
struct PortClaim {
    workspace_id: SpaceId,
    name: String,
    /// The caller's explicit settings, which an existing reservation must match.
    request: PortRequest,
    preferred: Option<u16>,
    env_var: String,
    reason: Option<String>,
    policy: ConflictPolicy,
    range: RangeInclusive<u16>,
    /// Set when the caller is scoped and the port requires approval.
    approval: Option<Lifetime>,
}

impl PortClaim {
    fn resolve(
        workspace_id: SpaceId,
        name: String,
        request: PortRequest,
        ports: Ports,
        caller: &Caller,
    ) -> Result<Self> {
        validate::lowercase_name("port", &name)?;
        let definition = ports.definitions.get(&name).cloned().unwrap_or_default();
        let preferred = request.port.or(definition.port);
        ensure!(preferred != Some(0), "port zero cannot be reserved");
        let reason = request.reason.clone().or(definition.reason);
        validate::reason("port", reason.as_deref())?;
        let default_env = default_env_var(&name);
        let env_var = match request.env_var.clone().or(definition.env) {
            Some(env_var) => {
                validate_env_var(&env_var, &default_env)?;
                env_var
            }
            None => default_env,
        };
        let policy = request
            .on_conflict
            .or(definition.on_conflict)
            .unwrap_or(ports.on_conflict);
        Ok(Self {
            workspace_id,
            name,
            request,
            preferred,
            env_var,
            reason,
            policy,
            range: ports.start..=ports.end,
            approval: (caller.needs_approval(definition.requires_approval))
                .then_some(definition.approval_lifetime),
        })
    }

    fn conflict(&self, requested: u16, outcome: &str) -> String {
        format!("port {}: {requested} is in use; {outcome}", self.name)
    }
}

/// The port a new reservation takes, or the free port it may only suggest
/// when its preferred port is taken.
enum Selection {
    Reserve(u16),
    Suggest { requested: u16, suggested: u16 },
}

/// Claim or renew atomically, returning the outcome and any port conflict to
/// report. Records and approval requests commit; a suggestion changes nothing.
fn claim_port(
    tx: &Write<'_>,
    records: &dyn Records,
    claim: PortClaim,
) -> Result<(Acquisition, Option<String>)> {
    store::require_ready(tx, &claim.workspace_id)?;
    let existing = store::ports(tx, Some(&claim.workspace_id))?;
    if let Some(reservation) = existing.iter().find(|p| p.name == claim.name) {
        let renewed = renew_reservation(tx, reservation, claim.request)?;
        return Ok((Acquisition::Allocation(Allocation::Granted(renewed)), None));
    }
    ensure!(
        !existing.iter().any(|p| p.env_var == claim.env_var),
        "environment variable already assigned to another port"
    );
    if let Some(lifetime) = claim.approval {
        let bound = PortSpecification {
            env: claim.env_var.clone(),
            on_conflict: claim.policy,
            preferred: claim.preferred,
            range: [*claim.range.start(), *claim.range.end()],
        };
        let approval = ApprovalRequest::new(
            &claim.workspace_id,
            Target::Port(claim.name.clone()),
            &claim.name,
            Specification::Port(bound),
            lifetime,
            claim.request.reason.as_deref(),
        );
        if let Some(approval) = records.approvals().check_approval(tx, approval)? {
            return Ok((
                Acquisition::Allocation(Allocation::Approval(Box::new(approval))),
                None,
            ));
        }
    }
    let port = match select_port(tx, &claim)? {
        Selection::Reserve(port) => port,
        Selection::Suggest {
            requested,
            suggested,
        } => {
            let conflict = claim.conflict(requested, &format!("suggested {suggested}"));
            let suggestion = PortSuggestion {
                workspace_id: claim.workspace_id,
                name: claim.name,
                requested_port: requested,
                suggested_port: suggested,
                env_var: claim.env_var,
                reason: claim.reason,
            };
            return Ok((Acquisition::Suggested(suggestion), Some(conflict)));
        }
    };
    let conflict = claim
        .preferred
        .filter(|requested| *requested != port)
        .map(|requested| claim.conflict(requested, &format!("reserved {port} instead")));
    let reservation = PortReservation {
        workspace_id: claim.workspace_id,
        name: claim.name,
        port,
        env_var: claim.env_var,
        reason: claim.reason,
    };
    insert_reservation(tx, &reservation)?;
    Ok((
        Acquisition::Allocation(Allocation::Granted(reservation)),
        conflict,
    ))
}

/// An existing reservation with the same name is returned again, refreshing
/// its reason, as long as the request does not contradict it.
fn renew_reservation(
    tx: &Write<'_>,
    existing: &PortReservation,
    request: PortRequest,
) -> Result<PortReservation> {
    ensure!(
        request.port.is_none_or(|port| port == existing.port)
            && request
                .env_var
                .as_ref()
                .is_none_or(|env| env == &existing.env_var),
        "port name already reserved with different settings; release it first"
    );
    let mut reservation = existing.clone();
    if let Some(reason) = request.reason {
        tx.execute(
            "UPDATE ports SET record=?3 WHERE workspace_id=?1 AND name=?2",
            params![
                reservation.workspace_id,
                reservation.name,
                store::port_record(Some(&reason))
            ],
        )?;
        reservation.reason = Some(reason);
    }
    Ok(reservation)
}

/// The preferred port when no reservation holds it and it is free, otherwise
/// the first free port in the range, which the conflict policy may only suggest.
fn select_port(tx: &Connection, claim: &PortClaim) -> Result<Selection> {
    let reserved = store::ports(tx, None)?;
    if let Some(port) = claim.preferred
        && !reserved.iter().any(|p| p.port == port)
        && available(port)?
    {
        return Ok(Selection::Reserve(port));
    }
    let Some(port) = first_available(&reserved, claim.range.clone(), available)? else {
        bail!(
            "no available TCP ports in {}..={}",
            claim.range.start(),
            claim.range.end()
        );
    };
    Ok(match (claim.preferred, claim.policy) {
        (Some(requested), ConflictPolicy::Suggest) => Selection::Suggest {
            requested,
            suggested: port,
        },
        _ => Selection::Reserve(port),
    })
}

fn insert_reservation(tx: &Write<'_>, reservation: &PortReservation) -> Result<()> {
    tx.execute(
        "INSERT INTO ports (workspace_id,name,port,env_var,record) VALUES (?1,?2,?3,?4,?5)",
        params![
            reservation.workspace_id,
            reservation.name,
            reservation.port,
            reservation.env_var,
            store::port_record(reservation.reason.as_deref())
        ],
    )?;
    Ok(())
}
