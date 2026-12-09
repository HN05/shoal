//! The members of the hub this machine joined.
use anyhow::Result;
use clap_complete::engine::CompletionCandidate;
use shoal_selectors::Selector;

use crate::client::connection::CommandPaths;
use shoal_ids::member_ids::MemberNumber;
use shoal_protocol::hub::{Member, MemberKind};

/// The hub's members: only its machines where `machines_only`, else its
/// devices too.
pub(super) async fn members(
    paths: &CommandPaths,
    machines_only: bool,
) -> Result<Vec<CompletionCandidate>> {
    let overview = crate::client::hub::members(paths).await?;
    Ok(member_candidates(&overview.members, machines_only))
}

/// Each member by its number, else by its ID while it has none, described
/// by its name.
pub(in crate::cli::completion) fn member_candidates(
    members: &[Member],
    machines_only: bool,
) -> Vec<CompletionCandidate> {
    (members.iter())
        .filter(|member| !machines_only || member.kind == MemberKind::Machine)
        .map(|member| {
            let value = match member.number == MemberNumber::default() {
                true => member.id.to_string(),
                false => Selector::from(member.number).to_string(),
            };
            CompletionCandidate::new(value).help(Some(member.name.clone().into()))
        })
        .collect()
}
