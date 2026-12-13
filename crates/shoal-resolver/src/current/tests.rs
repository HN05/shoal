use std::path::Path;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;

use super::*;
use crate::stand_in::{CHECKOUT, StandIn, stand_in};

async fn current_in(
    daemon: &StandIn,
    caller: &Caller,
    directory: Option<&str>,
    text: &str,
) -> Result<Resolved> {
    let current = text.parse().unwrap();
    resolve_current(daemon, caller, directory.map(Path::new), current).await
}

async fn user_in(directory: Option<&str>, text: &str) -> Result<Resolved> {
    current_in(&stand_in(), Caller::root(), directory, text).await
}

async fn scoped_to(space: &str, directory: Option<&str>, text: &str) -> Result<Resolved> {
    let caller = Caller::of_space(SpaceId::from(space.to_owned()));
    current_in(&stand_in(), &caller, directory, text).await
}

fn selector(result: Result<Resolved>) -> String {
    result.unwrap().selector.to_string()
}

fn refusal(result: Result<Resolved>) -> String {
    format!("{:#}", result.unwrap_err())
}

#[tokio::test]
async fn the_user_s_current_space_is_the_innermost_workspace_holding_the_directory() {
    assert_eq!(selector(user_in(Some("/work/three/src"), "s.").await), "s3");
    assert_eq!(selector(user_in(Some("/work/six"), ".").await), "s6");
    let refused = refusal(user_in(Some("/tmp"), "s.").await);
    assert!(refused.contains("`s.` names nothing here"), "{refused}");
}

#[tokio::test]
async fn a_scoped_caller_s_current_space_is_its_own_wherever_its_directory_is() {
    assert_eq!(
        selector(scoped_to("three", Some("/work/six"), "s.").await),
        "s3"
    );
    assert_eq!(selector(scoped_to("six", None, ".").await), "s6");
}

#[tokio::test]
async fn outside_every_workspace_the_innermost_is_the_checkout_s_repository_else_this_machine() {
    let checkout = format!("{CHECKOUT}/crates");
    assert_eq!(selector(user_in(Some(&checkout), ".").await), "r12");
    assert_eq!(selector(user_in(Some("/tmp"), ".").await), "m1");
    assert_eq!(selector(user_in(None, ".").await), "m1");
}

#[tokio::test]
async fn the_current_repository_is_the_space_s_else_the_checkout_s() {
    assert_eq!(selector(user_in(Some("/work/three"), "r.").await), "r12");
    let checkout = format!("{CHECKOUT}/crates");
    assert_eq!(selector(user_in(Some(&checkout), "r.").await), "r12");
    let refused = refusal(user_in(Some("/tmp"), "r.").await);
    assert!(refused.contains("`r.` names nothing here"), "{refused}");
}

#[tokio::test]
async fn the_parent_selector_stops_at_a_top_level_space() {
    assert_eq!(selector(scoped_to("six", None, "..").await), "s3");
    let refused = refusal(scoped_to("three", None, "..").await);
    assert!(refused.contains("s3 is top-level"), "{refused}");
}

#[tokio::test]
async fn the_parent_the_caller_does_not_read_is_refused_as_one_to_ask_for() {
    let mut daemon = stand_in();
    let six = (daemon.spaces.iter_mut()).find(|space| space.id.as_str() == "six");
    six.unwrap().parent = SpaceId::from("four".to_owned());
    let caller = Caller::of_space(SpaceId::from("six".to_owned()));
    let refused = current_in(&daemon, &caller, None, "..").await.unwrap_err();
    assert!(
        refused.downcast_ref::<OutsideReach>().is_some(),
        "{refused:#}"
    );
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("s6's parent is not a space you read"),
        "{refused}"
    );
}

#[tokio::test]
async fn the_current_pr_is_the_one_its_space_links_and_one_is_needed() {
    let resolved = scoped_to("three", None, "pr.").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "pr42");
    assert!(
        matches!(resolved.entity, Entity::Item { .. }),
        "{resolved:?}"
    );
    let refused = refusal(scoped_to("six", None, "pr.").await);
    assert!(refused.contains("s6 links no PR"), "{refused}");

    let mut daemon = stand_in();
    let three = &mut daemon.spaces[0];
    let second = crate::stand_in::url(LinkKind::Pr, 44);
    three.links.push((Relation::Opened, second));
    let caller = Caller::of_space(SpaceId::from("three".to_owned()));
    let refused = refusal(current_in(&daemon, &caller, None, "pr.").await);
    assert!(refused.contains("pr42, pr44"), "{refused}");
}

#[tokio::test]
async fn the_current_machine_is_this_one() {
    assert_eq!(selector(scoped_to("three", None, "m.").await), "m1");
}

#[test]
fn pr_dot_names_the_only_pr_of_the_space_s_repository_and_refuses_none_or_several() {
    let (space, repository) = (SpaceNumber::new(3), RepositoryNumber::new(12));
    let pr = |number| crate::stand_in::url(LinkKind::Pr, number);
    let (entity, selector) = the_pr(space, repository, vec![pr(42)]).unwrap();
    assert_eq!(selector.to_string(), "r12/pr42");
    assert!(matches!(entity, Entity::Item { url } if url == pr(42)));
    let none = format!("{:#}", the_pr(space, repository, Vec::new()).unwrap_err());
    assert!(none.contains("s3 links no PR"), "{none}");
    let several = format!(
        "{:#}",
        the_pr(space, repository, vec![pr(42), pr(44)]).unwrap_err()
    );
    assert!(several.contains("pr42, pr44"), "{several}");
}

#[tokio::test]
async fn worktree_lookup_follows_the_directory_and_checks_access_to_the_match() {
    let daemon = stand_in();
    let caller = Caller::of_space(SpaceId::from("three".to_owned()));
    let lookup = |path: &'static str| containing_worktree(&daemon, &caller, Path::new(path), None);
    let (id, _) = lookup("/work/six/src").await.unwrap().unwrap();
    assert_eq!(id.as_str(), "six");
    assert_eq!(lookup("/tmp").await.unwrap(), None);
    let denied = lookup("/work/four").await.unwrap_err();
    assert!(denied.is::<OutsideReach>(), "{denied:#}");
}
