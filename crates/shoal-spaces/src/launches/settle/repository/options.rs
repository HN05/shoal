//! The repositories a caller picks among: this machine's, then the origins
//! only other machines of the hub register.
use shoal_protocol::launches::settling::OriginOption;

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
/// origin only other machines register, with their names. Where the start
/// names a machine, `only` that machine's, those shared with the hub's
/// machines included.
pub(super) fn repository_options(
    here: Vec<Registered>,
    listed: Vec<Listed>,
    only: Option<&shoal_ids::member_ids::MemberId>,
) -> RepositoryOptions {
    let goes =
        |listed: &Listed| only.is_none_or(|only| listed.shared || &listed.machine_id == only);
    let there: Vec<&Listed> = listed.iter().filter(|listed| goes(listed)).collect();
    let keys = |listed: &Vec<&Listed>| -> Vec<String> {
        (listed.iter())
            .filter_map(|listed| listed.origin.clone())
            .collect()
    };
    let there_keys = keys(&there);
    let here: Vec<Registered> = (here.into_iter())
        .filter(|registered| {
            only.is_none()
                || registered.repository.shared_url.is_some()
                || (registered.origin.as_ref()).is_some_and(|origin| there_keys.contains(origin))
        })
        .collect();
    let here_keys: Vec<&String> = here
        .iter()
        .filter_map(|registered| registered.origin.as_ref())
        .collect();
    let mut elsewhere: Vec<OriginOption> = Vec::new();
    for listed in there {
        let (Some(origin), Some(url)) = (&listed.origin, &listed.url) else {
            continue;
        };
        if here_keys.contains(&origin) {
            continue;
        }
        let same = |option: &&mut OriginOption| {
            shoal_protocol::repository::url_key(&option.url) == *origin
        };
        match elsewhere.iter_mut().find(same) {
            Some(option) if !option.machines.contains(&listed.machine) => {
                option.machines.push(listed.machine.clone())
            }
            Some(_) => {}
            None => elsewhere.push(OriginOption {
                url: url.clone(),
                name: listed.name.clone(),
                machines: vec![listed.machine.clone()],
            }),
        }
    }
    RepositoryOptions {
        here: here
            .into_iter()
            .map(|registered| registered.repository)
            .collect(),
        elsewhere,
    }
}

#[cfg(test)]
mod tests;
