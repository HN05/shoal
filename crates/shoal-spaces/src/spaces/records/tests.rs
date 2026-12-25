use shoal_store::test_support::{migrated_with, seeds, write, write_with};

use super::*;
use crate::config::permissions::Acting;
use crate::model::Access;
use crate::stand_in::number_records::Unnumbered;

#[test]
fn a_recorded_mode_replaces_the_space_s_mode_and_narrowing() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let narrowing = PermissionsConfig {
        admin: Some(Acting::Deny),
        ..Default::default()
    };
    record_mode(&tx, &id, &ModeName::from("review"), &narrowing).unwrap();
    let state = tx.state();
    let space = shoal_store::spaces::space(&state, &id).unwrap();
    let mode = space.record.mode.clone();
    let recorded = shoal_store::narrowings::assigned(space.narrowing.clone()).unwrap();
    assert_eq!(
        (mode.as_ref().map(AsRef::as_ref), recorded),
        (Some("review"), narrowing)
    );
}

#[test]
fn a_renumbered_space_takes_its_new_number() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    renumber(&tx, &id, SpaceNumber::new(42)).unwrap();
    let number = shoal_store::spaces::number(&tx.state(), &id);
    assert_eq!(number, Some(SpaceNumber::new(42)));
}

#[test]
fn a_space_recorded_without_a_number_takes_the_smallest_one_free() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let narrowing = PermissionsConfig::default();
    let record = |id: &str, number: u32| {
        let id = SpaceId::from(id);
        let name = SpaceName::from(id.as_str().to_owned());
        let space = NewSpace {
            labels: &Default::default(),
            id: &id,
            repository_id: None,
            name: &name,
            number: SpaceNumber::new(number),
            mode: None,
            narrowing: &narrowing,
            created_at: crate::time::UnixTime::from_seconds(0),
            root_dir: None,
            worktree: None,
            disposable: false,
            hidden: false,
        };
        let number = new_number(&tx, &Unnumbered, &space).unwrap();
        insert(&tx, &space, number, false).unwrap();
        number
    };
    let numbers = [record("kept", 2), record("first", 0), record("second", 0)];
    assert_eq!(numbers.map(SpaceNumber::get), [2, 1, 3]);
}

#[test]
fn a_space_a_move_left_below_another_links_to_it_again_as_that_one_ends() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    for id in ["top", "below"] {
        let chat = shoal_protocol::test_support::chat(id, None, "chat", Path::new("/root"));
        seeds::chat(&tx, &chat).unwrap();
    }
    crate::spaces::export::staying::moved::record(&tx, &"below".into(), &"top".into());

    assert!(remove(&tx, &"top".into()).unwrap());

    let state = tx.state();
    let link = shoal_store::parent_records::link(&state, &"below".into())
        .unwrap()
        .clone();
    assert_eq!(link.parent_id, SpaceId::from("top"));
    let named = link.elsewhere.map(|listed| listed.name.to_string());
    assert_eq!(named.as_deref(), Some("top"));
    let left = crate::spaces::export::staying::left_below(&tx.state(), &"top".into());
    assert_eq!(left, Vec::<SpaceId>::new());
}

fn created_base(db: &rusqlite::Connection, id: &SpaceId) -> Option<String> {
    let entries = shoal_store::test_support::journal::entries(db).unwrap();
    let created = (entries.iter().rev())
        .filter(|entry| entry.space.as_ref() == Some(id))
        .find_map(|entry| match &entry.space_event()?.event {
            shoal_protocol::events::SpaceEvent::Created { base_ref, .. } => Some(base_ref.clone()),
            _ => None,
        });
    created.expect("a journaled creation")
}

#[test]
fn only_a_workspace_s_first_base_ref_amends_its_journaled_creation() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let created = shoal_protocol::events::SpaceEvent::Created {
        base_ref: None,
        base_workspace: None,
        parent: None,
    };
    shoal_store::journal::append(&tx, &id, created).unwrap();
    seeds::base_ref(&tx, &id, "refs/heads/main").unwrap();
    journal_base_ref(&tx, &id, Some("refs/heads/old".into())).unwrap();
    assert_eq!(created_base(&tx, &id), None);
    journal_base_ref(&tx, &id, None).unwrap();
    assert_eq!(created_base(&tx, &id).as_deref(), Some("refs/heads/main"));
}
fn leave_alone(tx: &shoal_store::Write<'_>, id: &SpaceId) -> anyhow::Result<()> {
    let reached = crate::accesses::records::reached_by(&tx.state(), id);
    leave_worktrees(tx, id, std::slice::from_ref(id), &reached)
}

fn removing(tx: &shoal_store::Write<'_>, id: &SpaceId) {
    let removing = crate::state::WorkspaceState::Removing;
    shoal_store::test_support::lifecycles::put_workspace(tx, id, removing).unwrap();
}

#[test]
fn a_worktree_that_goes_leaves_its_stack_on_its_base() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [lower, middle, upper] = [("lower", "low"), ("middle", "mid"), ("upper", "up")]
        .map(|(id, branch)| seeds::ready_workspace(&tx, "repo", id, branch).unwrap().id);
    seeds::stack(&tx, &middle, &lower).unwrap();
    seeds::stack(&tx, &upper, &middle).unwrap();
    let worktree = shoal_store::spaces::worktree_of(&tx.state(), &middle).unwrap();
    removing(&tx, &middle);

    leave_alone(&tx, &middle).unwrap();

    let state = tx.state();
    assert!(shoal_store::spaces::worktree_row(&state, &worktree).is_none());
    let base = shoal_store::spaces::base_workspace(&state, &upper);
    assert_eq!(base.as_ref(), Some(&lower));
}

#[test]
fn leaving_a_worktree_alone_removes_it() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let worktree = shoal_store::spaces::worktree_of(&tx.state(), &id).unwrap();
    crate::accesses::records::grant(
        &tx,
        &id,
        &worktree,
        Access::Write,
        Some(crate::model::WorktreeHold::default()),
    );
    let reader = seeds::ready_workspace(&tx, "repo", "reader", "other")
        .unwrap()
        .id;
    crate::accesses::records::grant(&tx, &reader, &worktree, Access::Read, None);
    removing(&tx, &id);

    leave_alone(&tx, &id).unwrap();

    assert!(shoal_store::spaces::worktree_row(&tx.state(), &worktree).is_none());
}

#[test]
fn a_worktree_left_alone_that_no_removal_holds_is_refused() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let worktree = shoal_store::spaces::worktree_of(&tx.state(), &id).unwrap();
    crate::accesses::records::grant(
        &tx,
        &id,
        &worktree,
        Access::Write,
        Some(crate::model::WorktreeHold::default()),
    );

    let left = leave_alone(&tx, &id).unwrap_err();

    assert!(left.to_string().contains("again"), "{left:#}");
    assert!(shoal_store::spaces::worktree_row(&tx.state(), &worktree).is_some());
}

#[test]
fn leaving_a_worktree_another_space_holds_keeps_it_for_that_space() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let worktree = shoal_store::spaces::worktree_of(&tx.state(), &id).unwrap();
    crate::accesses::records::grant(
        &tx,
        &id,
        &worktree,
        Access::Write,
        Some(crate::model::WorktreeHold::default()),
    );
    let keeper = seeds::ready_workspace(&tx, "repo", "keeper", "other")
        .unwrap()
        .id;
    crate::accesses::records::grant(
        &tx,
        &keeper,
        &worktree,
        Access::Read,
        Some(crate::model::WorktreeHold::default()),
    );

    leave_alone(&tx, &id).unwrap();

    let state = tx.state();
    assert!(shoal_store::spaces::worktree_row(&state, &worktree).is_some());
    let accessors = crate::accesses::records::accessors(&state, &worktree);
    let spaces: Vec<_> = accessors.iter().map(|access| &access.space).collect();
    assert_eq!(spaces, [&keeper]);
}

#[test]
fn a_directory_change_remembers_where_the_space_worked() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let previous = |tx: &shoal_store::Write<'_>| {
        let state = tx.state();
        let space = shoal_store::spaces::space(&state, &id).unwrap();
        (
            space.worktree.clone(),
            space.record.previous_directory.clone(),
        )
    };

    change_directory(&tx, &id, None);
    let left = PreviousDirectory::Worktree(WorktreeId::from("work".to_owned()));
    assert_eq!(previous(&tx), (None, Some(left)));

    change_directory(&tx, &id, Some(&WorktreeId::from("work".to_owned())));
    let back = (
        Some(WorktreeId::from("work".to_owned())),
        Some(PreviousDirectory::Checkout),
    );
    assert_eq!(previous(&tx), back);
}
