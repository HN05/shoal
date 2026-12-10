use shoal_selectors::Selector;
use std::{fs, path::Path};

use shoal_core::config::repo::local_config_path;
use shoal_core::test_support::{commit, commit_as, git, git_with_identity};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{assignments::Done, space_names::SpaceSelector};

use super::{Checked, Outcome};
use crate::{
    model::{Repository, Workspace},
    stand_in::{CONFIG, Fixture, watches::Queued},
    workspace_files::Attacher,
};

const ON: &str = "[conflicts]\nbetween_spaces = true\nsensitive = ['version']\n";

/// A daemon with the repository `repo`, whose local config is `config`, and
/// its workspaces `older` and `younger`, created in that order and a second
/// apart.
struct Pair {
    fixture: Fixture,
    queued: Queued,
    older: Workspace,
    younger: Workspace,
}

async fn pair(config: &str) -> Pair {
    pair_around(config, &[], |_| {}).await
}

/// [`pair`] with `before`, files and their text committed on the default
/// branch before either workspace started, and `between`, which changes the
/// default branch's checkout after `older` started and before `younger` did.
async fn pair_around(config: &str, before: &[(&str, &str)], between: impl FnOnce(&Path)) -> Pair {
    let queued = Queued::default();
    let watches = queued.clone();
    let fixture = Fixture::supplying(CONFIG, move |supplied| {
        supplied.alone();
        supplied.watches = Box::new(watches.clone());
    })
    .await;
    let repository = fixture.repository("repo").await;
    configure(&repository, config);
    for (file, text) in before {
        commit_file(&repository.path, file, text);
    }
    let create = async |branch: &str| {
        (fixture.create_workspace(&repository.id, branch.into(), None, None, None))
            .await
            .unwrap()
    };
    let older = create("older").await;
    between(&repository.path);
    let younger = create("younger").await;
    // A later second tells the younger apart, whatever the clock read.
    set_started_at(&fixture, &younger, 2_000_000_000).await;
    Pair {
        fixture,
        queued,
        older,
        younger,
    }
}

async fn set_started_at(fixture: &Fixture, workspace: &Workspace, at: i64) {
    let id = workspace.id.clone();
    (fixture.store)
        .write(move |db| {
            let at = crate::time::UnixTime::from_seconds(at);
            crate::spaces::records::set_created_at(db, &id, at)
        })
        .await
        .unwrap();
}

/// Write the repository's local config.
fn configure(repository: &Repository, config: &str) {
    let path = local_config_path(&repository.workspaces_dir);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, config).unwrap();
}

fn commit_file(checkout: &Path, file: &str, text: &str) {
    let path = checkout.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    commit(checkout, file);
}

/// Commit `file` under a subject that names the workspace, as separate work
/// has.
fn change(workspace: &Workspace, file: &str, text: &str) {
    let path = workspace.path.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    commit_as(
        &workspace.path,
        file,
        &format!("{file} in {}", workspace.id),
    );
}

async fn check(fixture: &Fixture) -> Vec<Checked> {
    let mut checked = (fixture.spaces.check_conflicts_between_spaces(&**fixture))
        .await
        .unwrap();
    checked.sort_by(|one, other| one.workspace.cmp(&other.workspace));
    checked
}

fn outcomes(checked: &[Checked]) -> Vec<Outcome> {
    checked.iter().map(|checked| checked.outcome).collect()
}

/// The messages queued for `workspace`'s branch since the last call.
fn reported(queued: &Queued, workspace: &Workspace) -> Vec<String> {
    let mut queued = queued.0.lock().unwrap();
    let (theirs, others): (Vec<_>, Vec<_>) =
        (queued.drain(..)).partition(|(id, _)| id == &workspace.id);
    *queued = others;
    theirs.into_iter().map(|(_, message)| message).collect()
}

#[tokio::test]
async fn conflicting_workspaces_each_hear_once_of_the_other_and_the_paths() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");

    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
    let to_older = reported(&queued, &older);
    let to_younger = reported(&queued, &younger);
    assert_eq!((to_older.len(), to_younger.len()), (1, 1));
    let named = format!(
        "space {} ({}), branch younger: tracked",
        Selector::from(younger.number),
        younger.name
    );
    assert!(to_older[0].contains(&named), "{}", to_older[0]);
    assert!(
        to_older[0].contains("its agent stacks it on this workspace"),
        "{}",
        to_older[0]
    );
    let stack = format!("`shoal branch base set {}`", Selector::from(older.number));
    assert!(to_younger[0].contains(&stack), "{}", to_younger[0]);

    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Unchanged; 2]);
    assert!(reported(&queued, &older).is_empty());
}

#[tokio::test]
async fn a_commit_that_leaves_the_pair_conflicting_reports_it_again() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    check(&fixture).await;
    reported(&queued, &older);
    reported(&queued, &younger);

    change(&younger, "tracked", "younger again\n");
    check(&fixture).await;
    assert_eq!(reported(&queued, &older).len(), 1);
    assert_eq!(reported(&queued, &younger).len(), 1);
}

#[tokio::test]
async fn a_commit_that_resolves_the_conflict_reports_nothing() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    check(&fixture).await;
    reported(&queued, &older);
    reported(&queued, &younger);

    change(&younger, "tracked", "older\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Clean; 2]);
    assert!(reported(&queued, &older).is_empty());
    assert!(reported(&queued, &younger).is_empty());
}

#[tokio::test]
async fn branches_that_change_no_file_in_common_get_no_trial_merge() {
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "older", "older\n");
    change(&younger, "younger", "younger\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Disjoint; 2]);
}

#[tokio::test]
async fn a_branch_built_on_the_other_forms_no_pair() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    (fixture.spaces)
        .set_base_workspace(
            &SpaceSelector::id(&younger.id),
            Some(older.name.to_string()),
        )
        .await
        .unwrap();
    assert!(check(&fixture).await.is_empty());
    assert!(reported(&queued, &older).is_empty());
}

#[tokio::test]
async fn a_done_side_drops_its_pairs() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    check(&fixture).await;
    reported(&queued, &older);
    reported(&queued, &younger);

    let selector = SpaceSelector::id(&younger.id);
    (fixture.spaces)
        .mark_space_done(&*fixture, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    change(&older, "tracked", "older again\n");
    assert!(check(&fixture).await.is_empty());
    assert!(reported(&queued, &older).is_empty());
}

#[tokio::test]
async fn sensitive_files_both_sides_changed_alike_are_reported() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    // Each side's own file keeps their histories, and so their heads, apart.
    change(&older, "older", "older\n");
    change(&older, "version", "2\n");
    change(&younger, "younger", "younger\n");
    change(&younger, "version", "2\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
    let to_older = reported(&queued, &older);
    assert!(
        to_older[0].contains("branch younger; changed on both sides: version"),
        "{}",
        to_older[0]
    );
}

#[tokio::test]
async fn a_repository_that_leaves_the_check_off_checks_nothing() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair("").await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    assert!(check(&fixture).await.is_empty());
    assert!(reported(&queued, &older).is_empty());
    assert!(reported(&queued, &younger).is_empty());
}

#[tokio::test]
async fn a_branch_that_forked_later_carries_the_default_branch_s_changes() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair_around(ON, &[], |checkout| {
        commit_file(checkout, "tracked", "main\n")
    })
    .await;
    change(&older, "tracked", "older\n");
    change(&younger, "younger", "younger\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
    let to_older = reported(&queued, &older);
    assert!(
        to_older[0].contains("branch younger: tracked"),
        "{}",
        to_older[0]
    );
}

#[tokio::test]
async fn a_file_conflicts_with_a_directory_of_its_name() {
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "foo", "a file\n");
    change(&younger, "foo/bar", "a directory's file\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
}

#[tokio::test]
async fn of_two_started_in_the_same_second_exactly_one_stacks() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    set_started_at(&fixture, &older, 2_000_000_000).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    check(&fixture).await;
    let stacks = [reported(&queued, &older), reported(&queued, &younger)]
        .iter()
        .filter(|messages| messages[0].contains("This workspace started later"))
        .count();
    assert_eq!(stacks, 1);
}

#[tokio::test]
async fn a_file_added_where_the_other_side_renamed_its_directory_conflicts() {
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair_around(ON, &[("old/a", "a\n")], |_| {}).await;
    git(&older.path, &["mv", "old", "new"]);
    git_with_identity(&older.path, &["commit", "-qm", "Rename old"]);
    change(&younger, "old/b", "b\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
}

#[tokio::test]
async fn new_sensitive_patterns_check_a_clean_pair_again() {
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair("[conflicts]\nbetween_spaces = true\n").await;
    change(&older, "older", "older\n");
    change(&older, "version", "2\n");
    change(&younger, "younger", "younger\n");
    change(&younger, "version", "2\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Clean; 2]);

    let repository = fixture
        .find_repository(&older.repository_id().clone())
        .await
        .unwrap();
    configure(&repository, ON);
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
}

#[tokio::test]
async fn changes_count_from_the_pairs_merge_base_past_a_commit_both_share() {
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "shared\n");
    let shared = git(&older.path, &["rev-parse", "HEAD"]);
    git(&younger.path, &["reset", "-q", "--hard", shared.trim()]);
    change(&younger, "tracked", "younger\n");
    // Back to the default branch's text, so only `older` changed nothing
    // there since the fork point.
    change(&older, "tracked", "initial\n");
    change(&older, "older", "older\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
}

#[tokio::test]
async fn a_rename_on_the_default_branch_between_the_forks_conflicts_with_a_file_added_before_it() {
    let rename = |checkout: &Path| {
        git(checkout, &["mv", "old", "new"]);
        git_with_identity(checkout, &["commit", "-qm", "Rename old"]);
    };
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair_around(ON, &[("old/a", "a\n")], rename).await;
    change(&older, "old/b", "b\n");
    change(&younger, "younger", "younger\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
}

#[tokio::test]
async fn a_file_added_above_a_directory_the_other_side_renamed_conflicts() {
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair_around(ON, &[("old/sub/a", "a\n")], |_| {}).await;
    git(&older.path, &["mv", "old", "new"]);
    git_with_identity(&older.path, &["commit", "-qm", "Rename old"]);
    change(&younger, "old/b", "b\n");
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
}

#[tokio::test]
async fn branches_with_several_merge_bases_get_a_trial_merge() {
    let Pair {
        fixture,
        queued: _,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    let older_head = git(&older.path, &["rev-parse", "HEAD"]);
    let younger_head = git(&younger.path, &["rev-parse", "HEAD"]);
    // Each merges the other's commit keeping its own text, which leaves
    // both commits as merge bases and neither side changed since its own.
    let merge = |workspace: &Workspace, other: &str| {
        let args = ["merge", "-q", "-s", "ours", "-m", "Merge", other.trim()];
        git_with_identity(&workspace.path, &args);
    };
    merge(&older, &younger_head);
    merge(&younger, &older_head);
    assert_eq!(outcomes(&check(&fixture).await), [Outcome::Reported; 2]);
}

#[tokio::test]
async fn a_workspace_stacked_through_another_forms_no_pair_with_the_bottom() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    let repository = older.repository_id().clone();
    let middle = (fixture.create_workspace(&repository, "middle".into(), None, None, None))
        .await
        .unwrap();
    let base = |stacked: &Workspace, on: &Workspace| {
        let (stacked, on) = (SpaceSelector::id(&stacked.id), on.name.to_string());
        let spaces = &fixture.spaces;
        async move { spaces.set_base_workspace(&stacked, Some(on)).await.unwrap() }
    };
    base(&middle, &older).await;
    base(&younger, &middle).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    assert!(check(&fixture).await.is_empty());
    assert!(reported(&queued, &older).is_empty());
}

#[tokio::test]
async fn a_done_workspace_in_the_middle_of_a_stack_keeps_it_one_stack() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    let repository = older.repository_id().clone();
    let middle = (fixture.create_workspace(&repository, "middle".into(), None, None, None))
        .await
        .unwrap();
    let base = |stacked: &Workspace, on: &Workspace| {
        let (stacked, on) = (SpaceSelector::id(&stacked.id), on.name.to_string());
        let spaces = &fixture.spaces;
        async move { spaces.set_base_workspace(&stacked, Some(on)).await.unwrap() }
    };
    base(&middle, &older).await;
    base(&younger, &middle).await;
    let selector = SpaceSelector::id(&middle.id);
    (fixture.spaces)
        .mark_space_done(&*fixture, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    assert!(check(&fixture).await.is_empty());
    assert!(reported(&queued, &older).is_empty());
}

#[tokio::test]
async fn a_renamed_branch_hears_of_its_conflict_again_under_its_new_name() {
    let Pair {
        fixture,
        queued,
        older,
        younger,
    } = pair(ON).await;
    change(&older, "tracked", "older\n");
    change(&younger, "tracked", "younger\n");
    check(&fixture).await;
    reported(&queued, &older);
    reported(&queued, &younger);

    let selector = SpaceSelector::id(&younger.id);
    (fixture.spaces)
        .rename_branch(&*fixture, &selector, "renamed", None)
        .await
        .unwrap();
    check(&fixture).await;
    assert_eq!(reported(&queued, &younger).len(), 1);
    assert!(reported(&queued, &older).is_empty());
}

#[test]
fn a_hub_that_cannot_be_read_keeps_the_other_machines_pairs() {
    let here = SpaceId::generate();
    let elsewhere = SpaceId::generate();
    let pass = |listed: Option<Vec<super::Listed>>| super::Pass {
        covered: Default::default(),
        here: [here.clone()].into(),
        elsewhere: tokio::sync::OnceCell::new_with(Some(listed)),
    };
    let unread = pass(None);
    assert!(unread.keeps_unread(&elsewhere));
    assert!(!unread.keeps_unread(&here));
    assert!(!pass(Some(Vec::new())).keeps_unread(&elsewhere));
}
