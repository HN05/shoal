use shoal_protocol::progress::Blocker;

use super::added_blockers;

fn issue(number: u32) -> Blocker {
    let url: shoal_forge_types::items::reference::ItemRef =
        format!("https://forge.test/team/app/issues/{number}")
            .parse()
            .unwrap();
    Blocker::from(url)
}

/// A claim judges the dependencies a pooled start carries, so finding them
/// again on its issue adds only those the forge records since.
#[test]
fn a_launch_adds_only_the_issue_blockers_it_does_not_carry() {
    let carried = [issue(1), Blocker::Space("s4".to_owned())];
    let found = vec![issue(1), issue(2)];
    assert_eq!(added_blockers(&carried, found, None), [issue(2)]);
}

#[test]
fn claiming_does_not_restore_a_removed_issue_dependency() {
    let mut pooled = shoal_protocol::launches::PooledSpace {
        id: "claimed".to_owned().into(),
        number: 7.into(),
        edits: Box::default(),
    };
    pooled
        .edits
        .ignored_dependencies
        .insert(issue(1).to_string());
    let found = vec![issue(1), issue(2)];
    assert_eq!(added_blockers(&[], found, Some(&pooled)), [issue(2)]);
}
