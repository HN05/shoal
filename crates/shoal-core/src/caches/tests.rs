use super::*;
use crate::{
    config::repo::{Cache, CacheAccess},
    presets,
};

#[test]
fn only_a_cache_directory_marked_for_the_repository_is_owned() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    fs::create_dir(layout.root()).unwrap();
    assert_eq!(layout.owned("go"), None, "unmarked");
    layout.remove().unwrap();
    fs::remove_dir(layout.root()).unwrap();
    Layout::new(root.path(), &"other".into())
        .prepare(&configured(&["go"]), None)
        .unwrap();
    assert_eq!(layout.owned("go"), None, "another repository's");
    Layout::new(root.path(), &"other".into()).remove().unwrap();
    let outside = root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    layout.prepare(&configured(&["go"]), None).unwrap();
    let shared = root.path().join(".caches/shared");
    assert_eq!(layout.owned("go"), Some(shared.join("go")));
    std::os::unix::fs::symlink(&outside, shared.join("linked")).unwrap();
    assert_eq!(layout.owned("linked"), None, "a symlinked cache");
    fs::rename(&shared, root.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(root.path().join("moved"), &shared).unwrap();
    assert_eq!(layout.owned("go"), None, "a symlinked shared directory");
}

fn configured(names: &[&str]) -> BTreeMap<String, Cache> {
    names
        .iter()
        .map(|name| ((*name).to_owned(), Cache::default()))
        .collect()
}

#[test]
fn caches_are_created_emptied_and_removed_only_when_owned() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let directory = root.path().join(".caches");
    assert!(
        layout
            .prepare(&BTreeMap::new(), None)
            .unwrap()
            .located()
            .is_empty()
    );
    assert!(!directory.exists());

    let directories = layout
        .prepare(&configured(&["go", "sccache"]), None)
        .unwrap();
    assert_eq!(directories["go"], root.path().join(".caches/shared/go"));
    fs::write(directories["go"].join("entry"), "cached").unwrap();
    let dropped = directory.join(SHARED).join("dropped");
    fs::create_dir(&dropped).unwrap();

    assert_eq!(layout.list().unwrap(), ["dropped", "go", "sccache"]);
    let plan = layout.plan().unwrap().unwrap();
    layout.move_aside(&plan).unwrap();
    let moved: Vec<_> = plan.inodes.into_keys().collect();
    assert_eq!(moved, ["shared/dropped", "shared/go", "shared/sccache"]);
    assert!(layout.list().unwrap().is_empty());
    assert!(!dropped.exists());
    assert!(directory.join(TRASH).is_dir());
    layout.purge().unwrap();
    assert!(!directory.join(TRASH).exists());
    let directories = layout
        .prepare(&configured(&["go", "sccache"]), None)
        .unwrap();

    let other = Layout::new(root.path(), &"other".into());
    assert!(other.prepare(&configured(&["go"]), None).is_err());
    assert!(other.plan().is_err());
    other.remove().unwrap();
    assert!(directories["sccache"].is_dir());

    layout.remove().unwrap();
    assert!(!directory.exists());
    assert!(layout.plan().unwrap().is_none());
}

#[test]
fn emptying_keeps_the_caches_of_preset_files() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let directories = layout
        .prepare(
            &configured(&[
                "go",
                presets::CARGO_CACHE,
                presets::XCODE_FILES_CACHE,
                presets::XCODE_CACHE,
            ]),
            None,
        )
        .unwrap();
    assert_eq!(layout.list().unwrap(), ["go", presets::XCODE_CACHE]);
    layout.move_aside(&layout.plan().unwrap().unwrap()).unwrap();
    layout.purge().unwrap();
    assert!(!directories["go"].exists());
    assert!(!directories[presets::XCODE_CACHE].exists());
    assert!(
        directories[presets::CARGO_CACHE]
            .join(presets::cargo::WRAPPER)
            .is_file()
    );
    let xcode = &directories[presets::XCODE_FILES_CACHE];
    assert!(xcode.join(presets::xcode::XCCONFIG).is_file());
    assert!(xcode.join(presets::xcode::BIN).join("xcodebuild").is_file());
    assert!(layout.list().unwrap().is_empty());
}

#[test]
fn a_changed_cache_set_keeps_every_directory() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let original = layout.prepare(&configured(&["go"]), None).unwrap();
    let plan = layout.plan().unwrap().unwrap();
    let added = layout.prepare(&configured(&["new"]), None).unwrap();
    assert!(layout.move_aside(&plan).is_err());
    assert!(added["new"].is_dir());
    assert!(original["go"].is_dir());
    fs::rename(&added["new"], root.path().join("new")).unwrap();
    fs::rename(&original["go"], root.path().join("old")).unwrap();
    layout.prepare(&configured(&["go"]), None).unwrap();
    assert!(layout.move_aside(&plan).is_err());
    assert!(original["go"].is_dir());
}

#[test]
fn a_retry_purges_only_the_interrupted_batches_in_its_plan() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let stage = || {
        layout.prepare(&configured(&["go"]), None).unwrap();
        layout.move_aside(&layout.plan().unwrap().unwrap()).unwrap()
    };
    drop(stage());
    let plan = layout.plan().unwrap().unwrap();
    let interrupted = plan.path.join(plan.inodes.keys().next().unwrap());
    assert!(interrupted.is_dir());
    let retry = layout.move_aside(&plan).unwrap();
    let later = stage();
    retry.remove().unwrap();
    assert!(!interrupted.exists());
    let remaining = layout.plan().unwrap().unwrap();
    assert_eq!(remaining.inodes.len(), 1, "{remaining:?}");
    later.remove().unwrap();
    assert!(layout.plan().unwrap().is_none());
}

#[test]
fn the_actions_cache_is_a_shared_cache_that_emptying_takes() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let actions = layout.actions().unwrap();
    assert_eq!(actions, root.path().join(".caches/shared/runner.actions"));
    assert_eq!(layout.owned(ACTIONS_CACHE), Some(actions.clone()));
    let plan = layout.plan().unwrap().unwrap();
    assert_eq!(Layout::names(&plan), [ACTIONS_CACHE]);
    layout.move_aside(&plan).unwrap();
    assert!(!actions.exists());
}

#[test]
fn each_worktree_keeps_its_own_copies_until_it_is_removed() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let mut caches = configured(&["go"]);
    let copy = Cache {
        access: CacheAccess::Copy,
        ..Cache::default()
    };
    caches.insert("frontend".into(), copy);
    let chat = layout.locate(&caches, None);
    assert_eq!(chat.unavailable(), ["frontend"]);
    assert_eq!(chat["go"], root.path().join(".caches/shared/go"));
    assert!(
        layout.private_worktrees().unwrap().is_empty(),
        "nothing created"
    );

    let (one, two): (WorktreeId, WorktreeId) = ("one".into(), "two".into());
    let first = layout
        .prepare(&caches, Some(&layout.private(&one)))
        .unwrap();
    let second = layout
        .prepare(&caches, Some(&layout.private(&two)))
        .unwrap();
    assert!(first.unavailable().is_empty());
    assert_eq!(first["go"], second["go"]);
    assert_eq!(
        first["frontend"],
        root.path().join(".caches/private/one/frontend")
    );
    assert!(second["frontend"].is_dir());
    fs::write(first["frontend"].join("entry"), "private").unwrap();
    assert_eq!(
        layout.private_worktrees().unwrap(),
        [one.clone(), two.clone()]
    );
    assert_eq!(
        layout.list().unwrap(),
        ["go"],
        "emptying takes shared caches"
    );

    layout.remove_private(&one).unwrap();
    assert!(!first["frontend"].exists());
    assert!(second["frontend"].is_dir());
    layout.remove_private(&one).unwrap();
    assert_eq!(
        layout.private_worktrees().unwrap(),
        std::slice::from_ref(&two)
    );

    let other = Layout::new(root.path(), &"other".into());
    assert!(other.private_worktrees().unwrap().is_empty());
    other.remove_private(&two).unwrap();
    assert!(
        second["frontend"].is_dir(),
        "another repository's directory"
    );
}

#[test]
fn work_that_claimed_no_exclusive_cache_finds_none() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let exclusive = |access| Cache {
        access,
        ..Cache::default()
    };
    let caches = BTreeMap::from([
        ("release".to_owned(), exclusive(CacheAccess::Wait)),
        ("scratch".to_owned(), exclusive(CacheAccess::None)),
    ]);
    let private = layout.private(&"one".into());
    let directories = layout.prepare(&caches, Some(&private)).unwrap();
    assert_eq!(directories.unavailable(), ["release", "scratch"]);
    assert!(directories.located().is_empty());
}

#[test]
fn work_finds_the_directories_its_claim_gives_it() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let exclusive = |access| Cache {
        access,
        ..Cache::default()
    };
    let caches = BTreeMap::from([
        ("docs".to_owned(), exclusive(CacheAccess::Wait)),
        ("other".to_owned(), exclusive(CacheAccess::Wait)),
        ("release".to_owned(), exclusive(CacheAccess::None)),
    ]);
    let claim = Claim {
        id: "claim".to_owned().into(),
        caches: BTreeMap::from([
            ("docs".into(), Directory::Held),
            ("release".into(), Directory::Temporary),
        ]),
    };
    let located = layout.locate(&caches, None).with(layout.claimed(&claim));
    let directories = layout.create(located).unwrap();
    assert_eq!(
        directories["docs"],
        root.path().join(".caches/exclusive/docs")
    );
    let temporary = root.path().join(".caches/temporary/claim/release");
    assert_eq!(directories["release"], temporary);
    assert!(directories["docs"].is_dir() && temporary.is_dir());
    assert!(directories.located().get("other").is_none(), "unclaimed");

    assert_eq!(
        layout.temporary_claims().unwrap(),
        std::slice::from_ref(&claim.id)
    );
    layout.remove_temporary(&claim.id).unwrap();
    assert!(!temporary.exists());
    assert!(directories["docs"].is_dir());
}

#[test]
fn a_worktree_that_still_shares_an_exclusive_cache_writes_elsewhere() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let earlier = layout.prepare(&configured(&["docs"]), None).unwrap();
    let exclusive = Cache {
        access: CacheAccess::Wait,
        ..Cache::default()
    };
    let caches = BTreeMap::from([("docs".to_owned(), exclusive)]);
    let held = (layout.locate(&caches, None)).with(layout.held([&"docs".to_owned()]));
    let held = layout.create(held).unwrap();
    assert_ne!(earlier["docs"], held["docs"]);

    assert_eq!(layout.list().unwrap(), ["docs"]);
    let plan = layout.plan().unwrap().unwrap();
    assert_eq!(Layout::names(&plan), ["docs"]);
    assert_eq!(plan.inodes.len(), 2, "{plan:?}");
    let purge = layout.move_aside(&plan).unwrap();
    assert!(!earlier["docs"].exists() && !held["docs"].exists());
    purge.remove().unwrap();
    assert!(layout.plan().unwrap().is_none());
}
