//! Rules the item lookup keeps for every set of spaces on this machine and
//! the others.
use std::collections::BTreeSet;

use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;

use super::{elsewhere, found_ids, space, wanted};
use crate::forge::items::link::LinkKind;
use shoal_protocol::model::ItemRole;

/// The repositories items belong to, so a number can name items of both.
const REPOSITORIES: [&str; 2] = ["app", "lib"];

/// A link: its relation, its repository, whether it is a PR, and its number.
type Link = (&'static str, usize, bool, u64);

fn url((_, repository, pr, number): &Link) -> String {
    let route = if *pr { "pulls" } else { "issues" };
    let repository = REPOSITORIES[*repository];
    format!("https://forge.example/team/{repository}/{route}/{number}")
}

/// A space's links, each item at most once, as a space has one relation
/// to an item.
fn links(relations: &'static [&'static str]) -> impl Strategy<Value = Vec<Link>> {
    let relation = proptest::sample::select(relations);
    vec((relation, 0..2usize, any::<bool>(), 7u64..9), 0..4).prop_map(|links| {
        let mut seen = BTreeSet::new();
        (links.into_iter())
            .filter(|link| seen.insert(url(link)))
            .collect()
    })
}

/// What the lookup asks for: a PR or an issue, its number, and the
/// repository of the URL that names it, if one does.
type Query = (bool, u64, Option<usize>);

/// This machine's spaces, which may relate to an item, the other machine's,
/// whose summaries carry only assigned and opened items, and the query.
fn inputs() -> impl Strategy<Value = (Vec<Vec<Link>>, Vec<Vec<Link>>, Query)> {
    let here = vec(links(&["assigned", "opened", "related"]), 0..4);
    let away = vec(links(&["assigned", "opened"]), 0..4);
    let query = (any::<bool>(), 7u64..9, proptest::option::of(0..2usize));
    (here, away, query)
}

/// The spaces whose own work the queried item is, with the relation and
/// the repository of each item that matched.
fn owners(
    here: &[Vec<Link>],
    away: &[Vec<Link>],
    (pr, number, repository): Query,
) -> Vec<(String, &'static str, usize)> {
    let named = |link: &&Link| {
        link.2 == pr && link.3 == number && repository.is_none_or(|wanted| wanted == link.1)
    };
    let spaces = (here.iter().enumerate()).map(|(index, links)| (format!("here-{index}"), links));
    let spaces = spaces
        .chain((away.iter().enumerate()).map(|(index, links)| (format!("away-{index}"), links)));
    spaces
        .flat_map(|(id, links)| {
            (links.iter())
                .filter(named)
                .filter(|link| link.0 != "related")
                .map(move |link| (id.clone(), link.0, link.1))
        })
        .collect()
}

fn role(relation: &str) -> ItemRole {
    match relation {
        "assigned" => ItemRole::Assigned,
        _ => ItemRole::Opened,
    }
}

/// The lookup's answer: the IDs and relations it finds, or its refusal.
fn lookup(
    here: &[Vec<Link>],
    away: &[Vec<Link>],
    (pr, number, repository): Query,
) -> anyhow::Result<Vec<(String, Option<ItemRole>)>> {
    let spaces: Vec<_> = (here.iter().enumerate())
        .map(|(index, links)| {
            let links: Vec<(&str, String)> = links.iter().map(|link| (link.0, url(link))).collect();
            let links: Vec<(&str, &str)> = links.iter().map(|(r, u)| (*r, u.as_str())).collect();
            space(&format!("here-{index}"), index as u32 + 1, &links)
        })
        .collect();
    let items: Vec<(String, Vec<(&str, String)>)> = (away.iter().enumerate())
        .map(|(index, links)| {
            let links = links.iter().map(|link| (link.0, url(link))).collect();
            (format!("away-{index}"), links)
        })
        .collect();
    let items: Vec<(&str, Vec<(&str, &str)>)> = (items.iter())
        .map(|(id, links)| {
            (
                id.as_str(),
                links.iter().map(|(r, u)| (*r, u.as_str())).collect(),
            )
        })
        .collect();
    let listings: Vec<_> = (items.iter().enumerate())
        .map(|(index, (id, links))| (*id, index as u32 + 50, links.as_slice()))
        .collect();
    let view = elsewhere(&listings);
    let kind = if pr { LinkKind::Pr } else { LinkKind::Issue };
    let input = match repository {
        Some(repository) => url(&("assigned", repository, pr, number)),
        None => number.to_string(),
    };
    found_ids(&wanted(kind, &input), &spaces, Some(&view))
}

proptest! {
    #![proptest_config(config())]

    /// It finds exactly the spaces assigned or that opened the item, never
    /// one that only relates to it, and refuses a number whose owners'
    /// items lie in several repositories.
    #[test]
    fn the_lookup_finds_the_owners_of_one_repository_assigned_first(
        (here, away, query) in inputs()
    ) {
        let owners = owners(&here, &away, query);
        let repositories: BTreeSet<usize> = owners.iter().map(|owner| owner.2).collect();
        let found = lookup(&here, &away, query);
        prop_assert_eq!(found.is_ok(), repositories.len() == 1, "{:?}", found);
        let Ok(found) = found else { return Ok(()) };
        let mut expected: Vec<(String, Option<ItemRole>)> = (owners.into_iter())
            .map(|(id, relation, _)| (id, Some(role(relation))))
            .collect();
        let mut sorted = found.clone();
        sorted.sort();
        expected.sort();
        prop_assert_eq!(sorted, expected);
        let roles: Vec<_> = found.iter().map(|(_, role)| *role).collect();
        prop_assert!(roles.is_sorted(), "{:?}", found);
    }
}
