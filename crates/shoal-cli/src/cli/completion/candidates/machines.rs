use anyhow::Result;
use clap_complete::engine::CompletionCandidate;
use shoal_selectors::Selector;

use crate::client::connection::CommandPaths;
use shoal_ids::member_ids::MemberNumber;
use shoal_protocol::hub::Member;

pub(super) async fn members(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let overview = crate::client::hub::members(paths).await?;
    Ok(member_candidates(&overview.members))
}

/// Each member by its number, else by its ID while it has none, described
/// by its name.
pub(in crate::cli::completion) fn member_candidates(
    members: &[Member],
) -> Vec<CompletionCandidate> {
    (members.iter())
        .map(|member| {
            let value = match member.number == MemberNumber::default() {
                true => member.id.to_string(),
                false => Selector::from(member.number).to_string(),
            };
            CompletionCandidate::new(value).help(Some(member.name.clone().into()))
        })
        .collect()
}
