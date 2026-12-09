//! `shoal network ls` and `shoal network revoke`.
use anyhow::Result;
use shoal_protocol::hub::{HubRole, Listener, Member, Overview, Revoked, RevokedMember};
use shoal_selectors::Selector;

use crate::{
    cli::{
        args::network::{NetworkLsArgs, NetworkRevokeArgs},
        context::CommandContext,
        leaf::LeafCommand,
        output::{Palette, Style},
        ui,
    },
    time::UnixTime,
};

impl LeafCommand for NetworkLsArgs {
    const PATH: &'static [&'static str] = &["network", "ls"];
    type Output = Overview;
}

impl LeafCommand for NetworkRevokeArgs {
    const PATH: &'static [&'static str] = &["network", "revoke"];
    type Output = Revoked;
}

pub(super) async fn list(ctx: &CommandContext<NetworkLsArgs>) -> Result<i32> {
    let overview = crate::client::hub::members(&ctx.paths).await?;
    ctx.show(overview, |overview| {
        let palette = Palette::stdout(false);
        outln!("{}", listener_line(&overview.listener));
        if let Some(line) = rollout_line(overview) {
            outln!("{line}");
        }
        for row in member_rows(overview, palette) {
            outln!("{row}");
        }
    })?;
    Ok(0)
}

/// What a line says of the hub's listener: where it listens, which Shoal
/// never encrypts, and the URL members reach it at.
fn listener_line(listener: &Listener) -> String {
    match (listener.address, &listener.error) {
        (Some(address), _) => format!(
            "Hub listening on {address}, unencrypted, at {}",
            listener.url
        ),
        (None, Some(error)) => format!("Hub not listening: {error}"),
        (None, None) => "Hub not listening".into(),
    }
}

/// What a line says of the rollout the hub records, if any.
fn rollout_line(overview: &Overview) -> Option<String> {
    let rollout = overview.rollout.as_ref()?;
    let hub = overview.members.iter().find(|member| member.hub);
    let running = hub.and_then(|hub| hub.version.as_deref()).unwrap_or("?");
    Some(super::rollout_line(rollout, running))
}

/// What `member`'s row says of its stage in the rollout the hub records.
fn stage(overview: &Overview, member: &Member) -> String {
    let machines = (overview.rollout.iter()).flat_map(|rollout| &rollout.machines);
    (machines.into_iter())
        .find(|machine| machine.member == member.id)
        .map(|machine| super::rollouts::stage_text(&machine.stage))
        .unwrap_or_default()
}

/// A row for each member, then for each revoked one whose number the hub
/// still holds back.
fn member_rows(overview: &Overview, palette: Palette) -> Vec<String> {
    let now = UnixTime::now();
    let revoked = (overview.revoked.iter()).map(|revoked| revoked_row(revoked, now));
    let rows = (overview.members.iter())
        .map(|member| {
            let (state, style) = state(member, now);
            [
                (
                    Selector::from(member.number).to_string(),
                    Some(Style::Muted),
                ),
                (member.name.clone(), Some(Style::Heading)),
                (member.kind.to_string(), None),
                (
                    member.version.clone().unwrap_or_default(),
                    Some(Style::Muted),
                ),
                (stage(overview, member), None),
                (state, Some(style)),
                (
                    (member.availability.as_ref())
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    None,
                ),
                (paused(member, now), Some(Style::Warning)),
                (
                    (member.unreported.as_ref())
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    Some(Style::Warning),
                ),
            ]
        })
        .chain(revoked)
        .collect();
    ui::aligned(rows, palette)
}

fn revoked_row(revoked: &RevokedMember, now: UnixTime) -> [ui::Cell; 9] {
    let member = &revoked.member;
    let state = format!("revoked {}", revoked.revoked_at.local_ago(now));
    [
        (
            Selector::from(member.number).to_string(),
            Some(Style::Muted),
        ),
        (member.name.clone(), Some(Style::Muted)),
        (member.kind.to_string(), None),
        (String::new(), None),
        (String::new(), None),
        (state, Some(Style::Muted)),
        (String::new(), None),
        (String::new(), None),
        (String::new(), None),
    ]
}

/// Whether the member is the hub or connected, as placement reads it: a
/// machine whose capacity the hub lacks takes no placed work.
fn state(member: &Member, now: UnixTime) -> (String, Style) {
    match (member.hub, member.connected, member.last_seen) {
        (true, _, _) if member.undescribed() => ("hub, undescribed".into(), Style::Warning),
        (true, _, _) => ("hub".into(), Style::Success),
        (false, true, _) if member.undescribed() => ("undescribed".into(), Style::Warning),
        (false, true, _) => ("connected".into(), Style::Success),
        (false, false, Some(seen)) => (format!("seen {}", seen.local_ago(now)), Style::Warning),
        (false, false, None) => ("never connected".into(), Style::Warning),
    }
}

fn paused(member: &Member, now: UnixTime) -> String {
    let since = (member.capacity.as_ref()).and_then(|capacity| capacity.paused);
    since
        .map(|since| format!("paused {}", since.local_ago(now)))
        .unwrap_or_default()
}

/// The member may still hold the values it fetched of settings from other
/// machines, so the report names them.
pub(super) async fn revoke(ctx: &CommandContext<NetworkRevokeArgs>, member: String) -> Result<i32> {
    let revoked = crate::client::hub::revoke(&ctx.paths, member).await?;
    let message = revoked_message(&revoked, UnixTime::now());
    ctx.emit_styled(Style::Success, &message, revoked)?;
    Ok(0)
}

fn revoked_message(revoked: &Revoked, now: UnixTime) -> String {
    let member = &revoked.member;
    let mut message = format!(
        "Revoked the credential of {} {} ({})",
        member.kind,
        member.label(),
        member.id
    );
    if !revoked.fetched.is_empty() {
        message.push_str(&format!(
            "\n{} may still hold these values it fetched; rotate them:",
            member.name
        ));
    }
    for fetched in &revoked.fetched {
        message.push_str(&format!(
            "\n  {} from {}, last {}",
            fetched.setting,
            fetched.machine,
            fetched.last_at.local_ago(now)
        ));
    }
    message
}

pub(in crate::cli::commands) fn role_line(role: &HubRole) -> String {
    match role {
        HubRole::Hub {
            listener,
            availability,
        } => format!("{}; availability {availability}", listener_line(listener)),
        HubRole::Member {
            membership,
            route,
            connected,
            problem,
            availability,
        } => {
            let state = match (connected, problem) {
                (true, _) => "connected".to_owned(),
                (false, Some(problem)) => format!("not connected: {problem}"),
                (false, None) => "not connected".to_owned(),
            };
            let availability = (availability.as_ref())
                .map(|availability| format!("; availability {availability}"))
                .unwrap_or_default();
            let number = match membership.number.get() {
                0 => String::new(),
                number => format!("{number} "),
            };
            format!(
                "Member of the network as {number}{} ({}) through {route}, {state}{availability}",
                membership.name, membership.member
            )
        }
    }
}

#[cfg(test)]
mod tests;
