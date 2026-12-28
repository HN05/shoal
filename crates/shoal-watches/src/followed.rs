//! Which sections a watch follows. A new section must say so here.
use shoal_selectors::{Member, Path, Section};

/// Why nobody may save a watch of `path`, whose reads take too much for one
/// that repeats them; none where they may.
pub(crate) fn refusal(path: &Path) -> Option<String> {
    let section = match &path.member {
        Some(Member::Section(section) | Member::Entry { section, .. }) => *section,
        Some(Member::Property(_) | Member::Lease { .. } | Member::LeaseValue { .. }) | None => {
            return None;
        }
    };
    match section {
        Section::Catalog => Some(format!(
            "{path} lists what the configuration offers, which a watch does not follow; watch \
             the leases a space holds, such as s12/ports"
        )),
        Section::Progress
        | Section::Blockers
        | Section::Log
        | Section::Diff
        | Section::Conflicts
        | Section::Edits
        | Section::Checkpoints
        | Section::Files
        | Section::Leases
        | Section::Ports
        | Section::Sims
        | Section::Containers
        | Section::Resources
        | Section::Repos
        | Section::Secrets
        | Section::History
        | Section::Sessions
        | Section::Usage
        | Section::Permissions
        | Section::Cleanup
        | Section::Config
        | Section::Queue
        | Section::Branches
        | Section::Commits
        | Section::Jobs
        | Section::Code => None,
    }
}

#[cfg(test)]
mod tests;
