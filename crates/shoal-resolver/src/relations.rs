use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sections::RelationSummary;
use shoal_selectors::{Filter, Kind, Selector, Set};

use crate::daemon::Daemon;
use crate::resolution::Context;
use crate::sets::{self, Candidate, steps};

/// How many entities each step from the entity `selector` names reaches,
/// and how many of those need attention, with each source that listed only
/// part of its members or could not be read. A step whose records Shoal
/// does not keep is left out.
pub async fn relation_counts(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    selector: Selector,
) -> Result<(Vec<RelationSummary>, Vec<String>)> {
    let context = Context::of(daemon, context).await?;
    let selector = context.reader.whole(selector);
    let graph = sets::load(daemon, caller).await?;
    let mut partial = graph.partial.clone();
    let mut counts = Vec::new();
    for step in selector.kind().steps() {
        let Some(set) = Set::step(selector, step) else {
            continue;
        };
        if set.relation().is_some_and(steps::unrecorded) {
            continue;
        }
        let (members, left_out) = match sets::members(daemon, caller, &context, &graph, &set).await
        {
            Ok(read) => read,
            Err(error) => {
                partial.push(format!("{set} could not be read: {error:#}"));
                continue;
            }
        };
        partial.extend(left_out);
        // A step can reach one entity twice, as an alert's sender that is
        // also its recipient.
        let mut members = members;
        let mut seen = std::collections::HashSet::new();
        members.retain(|member| seen.insert(member.selector));
        if members.is_empty() {
            continue;
        }
        counts.push(RelationSummary {
            step,
            total: members.len(),
            noted: members
                .iter()
                .filter(|member| needs_attention(member))
                .count(),
        });
    }
    Ok((counts, partial))
}

fn needs_attention(member: &Candidate) -> bool {
    let attention: &[Filter] = match member.selector.kind() {
        Kind::Space => &[Filter::Blocked, Filter::Waiting],
        Kind::Thread => &[Filter::Waiting],
        Kind::Alert => &[Filter::Unread],
        Kind::Machine => &[Filter::Offline],
        Kind::Repository | Kind::Issue | Kind::Pr | Kind::Ci | Kind::Approval => &[],
        Kind::Post | Kind::Review => &[],
    };
    member.holds.iter().any(|filter| attention.contains(filter))
}

#[cfg(test)]
mod tests;
