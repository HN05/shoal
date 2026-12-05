//! The repositories a caller picks among: this machine's, then the origins
//! only other machines of the hub register.
use shoal_ids::member_ids::MemberId;
use shoal_protocol::launches::settling::OriginOption;
use shoal_protocol::repository::by_origin::by_origin;

use crate::launches::origins::Listed;
use crate::model::Repository;

/// The repositories a caller picks among: this machine's, then the origins
/// only other machines register.
#[derive(Debug, Default)]
pub(super) struct RepositoryOptions {
    pub here: Vec<Repository>,
    pub elsewhere: Vec<OriginOption>,
}

/// A repository this machine registers, with the key machines match its
/// origin by, if it has one.
pub(super) struct Registered {
    pub repository: Repository,
    pub origin: Option<String>,
}

/// The repositories a start may go in: all of this machine's, then each
/// origin only other machines register, with their names, one entry per
/// repository as `shoal repo ls` lists them. Where the start names a
/// machine, `only` that machine's, those shared with the hub's machines
/// included.
pub(super) fn repository_options(
    here: Vec<Registered>,
    listed: Vec<Listed>,
    only: Option<&MemberId>,
) -> RepositoryOptions {
    let goes =
        |listed: &Listed| only.is_none_or(|only| listed.shared || &listed.machine_id == only);
    let here = (here.into_iter()).map(|registered| (registered.repository, registered.origin));
    let there = (listed.into_iter()).filter(goes).map(|listed| {
        let origin = listed.origin.clone();
        (listed, origin)
    });
    let mut options = RepositoryOptions::default();
    for entry in by_origin(here, there) {
        match entry.here {
            Some(repository) => {
                let offered = only.is_none()
                    || repository.shared_url.is_some()
                    || !entry.elsewhere.is_empty();
                if offered {
                    options.here.push(repository);
                }
            }
            None => options.elsewhere.extend(origin_option(entry.elsewhere)),
        }
    }
    options
}

/// The option for an origin only `listed`, other machines' registrations,
/// have; none for a repository without one, which a start cannot name.
fn origin_option(listed: Vec<Listed>) -> Option<OriginOption> {
    let first = listed.first()?;
    first.origin.as_ref()?;
    let url = listed.iter().find_map(|listed| listed.url.clone())?;
    let mut machines: Vec<String> = Vec::new();
    for listed in &listed {
        if !machines.contains(&listed.machine) {
            machines.push(listed.machine.clone());
        }
    }
    Some(OriginOption {
        url,
        name: first.name.clone(),
        machines,
    })
}

#[cfg(test)]
mod tests;
