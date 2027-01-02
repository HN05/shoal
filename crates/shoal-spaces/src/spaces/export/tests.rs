use crate::scope::Caller;
use shoal_ids::move_tickets::MoveTicket;
use std::{collections::BTreeMap, fs, path::Path};

use anyhow::Result;

use crate::execution::recovery::Copied;
use crate::notifications::AlertKind;
use crate::restore::SpaceImport;
use crate::stand_in::Fixture;
use crate::stand_in::hub::ListedOn;
use crate::stand_in::relay::{Delivered, KeepingCheckpoints};
use crate::{
    model::{RemovedSpace, Repository, Space, Workspace},
    protocol::operations::{Ended, Outcome},
    removal::{InspectionPolicy, UnsavedWork},
    transfer::{
        Carrying, ExportedSpace, ImportedFile, ImportedSessionFile, Manifest, ManifestExt,
        MoveDestination, MoveFailure, MoveReport, PackagedSpace, PackagedSpaceExt, Parts,
    },
};
use shoal_core::test_support::{commit, git};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::{Retired, Retirement};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transfer::CarriedRecord;

struct Import {
    manifest: Manifest,
    bundles: BTreeMap<SpaceId, tempfile::NamedTempFile>,
    sessions: Vec<ImportedSessionFile>,
    files: BTreeMap<SpaceId, Vec<ImportedFile>>,
    _directory: tempfile::TempDir,
}

impl Import {
    fn read(input: &mut &[u8]) -> Result<Self> {
        let directory = tempfile::tempdir()?;
        let manifest = crate::transfer::read_manifest(input)?;
        let Parts {
            sessions,
            files,
            bundles,
        } = Parts::read(input, &manifest, directory.path())?;
        Ok(Self {
            manifest,
            bundles,
            sessions,
            files,
            _directory: directory,
        })
    }
}

async fn exporter() -> (Fixture, Repository) {
    let manager = Fixture::new().await;
    let repo = with_origin(&manager).await;
    (manager, repo)
}

async fn with_origin(manager: &Fixture) -> Repository {
    let repo = manager.repository("repo").await;
    let origin = manager.root.path().join("origin.git");
    let origin = origin.to_str().unwrap();
    git(
        manager.root.path(),
        &["init", "-q", "--bare", "-b", "main", origin],
    );
    git(&repo.path, &["remote", "add", "origin", origin]);
    git(&repo.path, &["push", "-q", "-u", "origin", "main"]);
    git(&repo.path, &["remote", "set-head", "origin", "main"]);
    repo
}

async fn running_chat(manager: &Fixture, name: &str) -> crate::model::Space {
    let repo = manager.repository("repo").await;
    let chat = manager.chat(name, "chat", Some(&repo), None).await;
    manager.run_agent(&chat.id).await;
    chat
}

async fn removed_chat(
    manager: &Fixture,
    name: &str,
    mode: &str,
    session: Option<&str>,
) -> crate::model::Space {
    let repo = manager.repository("repo").await;
    let chat = manager.chat(name, mode, Some(&repo), None).await;
    manager.run_agent(&chat.id).await;
    if let Some(session) = session {
        manager.report_session(&chat.id, session);
    }
    manager
        .spaces
        .remove_selected(
            &**manager,
            &SpaceSelector::id(&chat.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    chat
}

async fn working_below(
    manager: &Fixture,
    repository: &Repository,
    name: &str,
    parent: &SpaceId,
) -> Workspace {
    let workspace = manager
        .spaces
        .create_workspace_below(
            &**manager,
            repository.id.clone().into(),
            name.into(),
            None,
            Default::default(),
            parent.clone(),
        )
        .await
        .unwrap();
    manager.run_agent(&workspace.id).await;
    manager.report(&workspace.id, crate::state::AgentState::Working);
    workspace
}

fn chat_import(repository: Option<&Repository>, chat: RemovedSpace) -> SpaceImport {
    SpaceImport {
        notice_sequence: Default::default(),
        threads: Vec::new(),
        files: Vec::new(),
        heard: Default::default(),
        repository: repository.map(|repository| (&repository.id).into()),
        bundle: None,
        prerequisite: None,
        watches: None,
        space: chat,
        copy: false,
        session_files: Vec::new(),
        copies: Default::default(),
        recorded: Default::default(),
        claim: crate::transfer::Claim::Plain,
    }
}

async fn export(manager: &Fixture, selector: &str, file: &Path) -> Result<ExportedSpace> {
    let selector = manager.named(selector).await;
    let (all, file) = (UnsavedWork::All, file.to_owned());
    let moving = manager.move_to_file(&selector, all, file, &Carrying::Subtree);
    Ok(moving.await?.0)
}

fn warns_of(exported: &ExportedSpace, name: &str) -> bool {
    (exported.warnings.iter()).any(|warning| warning.contains(name))
}

async fn export_removed(manager: &Fixture, id: &SpaceId, file: &Path) -> Result<ExportedSpace> {
    manager
        .spaces
        .export_removed_space(
            &**manager,
            &SpaceSelector::id(id),
            file.to_owned(),
            &Carrying::Subtree,
        )
        .await
}

async fn space(manager: &Fixture, id: &SpaceId) -> Space {
    manager.spaces.find_space(id).await.unwrap().unwrap()
}

async fn tree(manager: &Fixture, repo: &Repository) -> [SpaceId; 3] {
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&worker.id);
    let base = Some("worker".to_owned());
    let child = (manager.spaces.create_child(
        &**manager,
        &selector,
        "child".into(),
        base,
        Default::default(),
    ))
    .await
    .unwrap();
    fs::write(child.path.join("work"), "work\n").unwrap();
    commit(&child.path, "work");
    fs::write(child.path.join("scratch"), "notes\n").unwrap();
    let notes = manager
        .chat("notes", "chat", Some(repo), Some(&child.id))
        .await;
    [worker.id, child.id, notes.id]
}

async fn open_carried(
    manager: &Fixture,
    imported: crate::transfer::ImportedPackage,
) -> Vec<SpaceId> {
    let mut opened = vec![imported.restored.space.id.clone()];
    for carried in imported.carried {
        let CarriedRecord::Recorded { space, .. } = carried else {
            panic!("a carried space was not recorded: {carried:?}");
        };
        let selector = SpaceSelector::id(&space);
        (manager
            .spaces
            .restore_space(&**manager, &selector, None, Caller::root()))
        .await
        .unwrap();
        opened.push(space);
    }
    opened
}

async fn placed(manager: &Fixture, id: &SpaceId) -> (Workspace, Option<SpaceId>) {
    let workspace = manager.spaces.workspace_by_id(id).await.unwrap();
    let parent = workspace.parent.as_ref().map(|parent| parent.id.clone());
    (workspace, parent)
}

async fn import(manager: &Fixture, repo: &Repository, file: &[u8]) -> crate::model::RestoredSpace {
    let import = Import::read(&mut &file[..]).unwrap();
    let packaged = packaged_workspace(&import.manifest);
    import_record(manager, repo, &import, packaged.record.clone()).await
}

async fn import_here(
    manager: &Fixture,
    repo: &Repository,
    file: &[u8],
) -> crate::model::RestoredSpace {
    let import = Import::read(&mut &file[..]).unwrap();
    let sessions = import
        .manifest
        .sessions_on(crate::process::machine::id().as_deref(), None);
    let workspace = packaged_workspace(&import.manifest).record_with(sessions);
    import_record(manager, repo, &import, workspace).await
}

async fn import_record(
    manager: &Fixture,
    repo: &Repository,
    import: &Import,
    workspace: RemovedSpace,
) -> crate::model::RestoredSpace {
    let packaged = packaged_workspace(&import.manifest);
    let import = SpaceImport {
        notice_sequence: Default::default(),
        threads: packaged.threads.clone(),
        files: (import.files.get(&workspace.space_id).into_iter().flatten())
            .map(ImportedFile::carried)
            .collect(),
        heard: packaged.heard.clone(),
        repository: Some((&repo.id).into()),
        bundle: (import.bundles.get(&workspace.space_id)).map(|bundle| bundle.path().to_owned()),
        prerequisite: packaged.prerequisite.clone(),
        watches: packaged.watches.clone(),
        space: workspace,
        copy: import.manifest.copy.is_some(),
        session_files: Vec::new(),
        copies: Default::default(),
        recorded: Default::default(),
        claim: crate::transfer::Claim::Plain,
    };
    match manager
        .spaces
        .import_space(&**manager, import)
        .await
        .unwrap()
    {
        restored if restored.space.worktree().is_some() => restored,
        restored => panic!("the import opened no worktree: {restored:?}"),
    }
}

fn packaged_workspace(manifest: &Manifest) -> &PackagedSpace {
    assert!(
        manifest.space.record.worktree.is_some(),
        "a chat package: {manifest:?}"
    );
    &manifest.space
}

#[tokio::test]
async fn a_chat_whose_package_cannot_be_written_stays_here() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    running_chat(&manager, "unwritten").await;
    let chat = manager.spaces.chats().await.unwrap().remove(0);
    manager.report_session(&chat.id, "s1");
    let file = root.path().join("unwritten.shoal");
    fs::write(&file, "kept").unwrap();

    assert!(export(&manager, "unwritten", &file).await.is_err());
    assert_eq!(manager.spaces.chats().await.unwrap()[0].id, chat.id);
    assert_eq!(fs::read_to_string(&file).unwrap(), "kept");
}

#[tokio::test]
async fn a_removed_chat_without_a_session_exports_with_a_warning() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let chat = removed_chat(&manager, "talk", "chat", None).await;
    let file = root.path().join("talk.shoal");

    let exported = export_removed(&manager, &chat.id, &file).await.unwrap();
    assert!(warns_of(&exported, "talk"), "{:?}", exported.warnings);
    assert!(file.exists());
    assert_eq!(manager.spaces.removed_spaces().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_chat_without_a_repository_moves_and_copies_for_root_dir() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let chat = manager.chat("lead", "orchestrate", None, None).await;
    manager.run_agent(&chat.id).await;
    manager.report_session(&chat.id, "s1");
    let selector = SpaceSelector::id(&chat.id);
    let copy = root.path().join("copy.shoal");
    let moved = root.path().join("lead.shoal");

    manager
        .spaces
        .copy_space(&*manager, &selector, None, copy.clone(), &Carrying::Subtree)
        .await
        .unwrap();
    let all = UnsavedWork::All;
    let moving = manager.move_to_file(&selector, all, moved.clone(), &Carrying::Subtree);
    let (_, removal) = moving.await.unwrap();
    assert!(removal.removed);
    assert!(manager.spaces.chats().await.unwrap().is_empty());
    for file in [&copy, &moved] {
        let import = Import::read(&mut &fs::read(file).unwrap()[..]).unwrap();
        let packaged = &import.manifest.space.record;
        assert!(packaged.worktree.is_none());
        assert_eq!(packaged.repository_id, None);
        assert_eq!(import.manifest.remote_url, None);
    }
}

#[tokio::test]
async fn an_import_claims_no_space_whose_record_is_not_on_the_disk() {
    let source = Fixture::new().await;
    let chat = removed_chat(&source, "notes", "chat", Some("s1")).await;
    let file = source.root.path().join("notes.shoal");
    export_removed(&source, &chat.id, &file).await.unwrap();
    let import = Import::read(&mut &fs::read(&file).unwrap()[..]).unwrap();
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    manager.store.fail_syncs();

    let refused = (manager.spaces)
        .import_space(
            &*manager,
            chat_import(Some(&repo), import.manifest.space.record),
        )
        .await
        .unwrap_err();

    assert!(
        format!("{refused:#}").contains("fails syncs"),
        "{refused:#}"
    );
    assert_eq!(
        crate::refusal::Reason::of(&refused),
        Some(crate::refusal::Reason::NotImported)
    );
    assert!(manager.spaces.removed_spaces().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_copy_whose_record_is_not_on_the_disk_goes_and_leaves_the_original() {
    let manager = Fixture::new().await;
    let chat = removed_chat(&manager, "notes", "chat", Some("s1")).await;
    let file = manager.root.path().join("notes.shoal");
    export_removed(&manager, &chat.id, &file).await.unwrap();
    let import = Import::read(&mut &fs::read(&file).unwrap()[..]).unwrap();
    let copy = SpaceImport {
        repository: (chat.repository_id()).map(|id| id.clone().into()),
        copy: true,
        ..chat_import(None, import.manifest.space.record)
    };
    manager.store.fail_syncs();

    let refused = manager.spaces.import_space(&*manager, copy).await;

    let error = refused.expect_err("the import is refused");
    assert!(format!("{error:#}").contains("fails syncs"), "{error:#}");
    let recorded = manager.spaces.removed_spaces().await.unwrap();
    let recorded: Vec<_> = (recorded.iter()).map(|space| &space.space_id).collect();
    assert_eq!(recorded, [&chat.id]);
}

#[tokio::test]
async fn an_import_under_the_id_of_a_space_here_is_refused_before_recording_it() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let chat = removed_chat(&manager, "notes", "chat", Some("s1")).await;
    let file = root.path().join("notes.shoal");
    export_removed(&manager, &chat.id, &file).await.unwrap();
    let selector = SpaceSelector::id(&chat.id);
    manager
        .spaces
        .restore_space(&*manager, &selector, None, Caller::root())
        .await
        .unwrap();
    let import = Import::read(&mut &fs::read(&file).unwrap()[..]).unwrap();
    let repository = (chat.repository_id()).map(|id| id.clone().into());
    let space = SpaceImport {
        repository,
        ..chat_import(None, import.manifest.space.record)
    };

    let refused = manager
        .spaces
        .import_space(&*manager, space)
        .await
        .unwrap_err();

    assert_eq!(
        crate::refusal::Reason::of(&refused),
        Some(crate::refusal::Reason::NotImported)
    );
    assert!(manager.spaces.removed_spaces().await.unwrap().is_empty());
    assert!(
        manager
            .spaces
            .find_space(&chat.id)
            .await
            .unwrap()
            .is_some_and(|space| space.worktree().is_none())
    );
}

#[tokio::test]
async fn a_retired_workspace_keeps_a_checkpoint_and_leaves_the_spaces_below_it() {
    let (manager, repo) = exporter().await;
    let fix = manager
        .create_workspace(repo.id.clone(), "fix".into(), None, None, None)
        .await
        .unwrap();
    let below = manager
        .chat("below", "chat", Some(&repo), Some(&fix.id))
        .await;
    let space = space(&manager, &fix.id).await;
    let opens = retired(
        manager
            .spaces
            .retire_space(&*manager, &space, false)
            .await
            .unwrap(),
    )
    .opens;
    let removed = (manager.spaces.removed_spaces().await.unwrap().into_iter())
        .find(|removed| removed.space_id == fix.id)
        .unwrap();
    let number = removed.worktree.as_deref().unwrap().checkpoint.number;
    let copy = format!("--copy {} --checkpoint {number}", fix.id);
    assert!(opens.contains(&copy), "{opens}");
    assert!(
        manager
            .spaces
            .find_space(&below.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_copy_a_move_takes_retires_once_the_move_kept_it_here_without_its_agents() {
    let kept_moves = crate::stand_in::claims::CountsKeptMoves::default();
    let counted = kept_moves.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        daemon.claims = Box::new(counted.clone());
    })
    .await;
    let repo = with_origin(&manager).await;
    let fix = (manager.create_workspace(&repo.id, "fix".into(), None, None, None))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&fix.id);
    let ticket = MoveTicket::from("ticket".to_owned());
    let packing = crate::spaces::MovePacking {
        unsaved: UnsavedWork::All,
        destination: MoveDestination::Machine(crate::transfer::MachineDestination {
            machine: "desk".into(),
            member: None,
            resume: true,
        }),
        carrying: Carrying::Selected(Vec::new()),
        again: false,
        ticket: ticket.clone(),
    };
    (manager.spaces)
        .export_moving_space(&*manager, &selector, packing)
        .await
        .unwrap();

    let moving = space(&manager, &fix.id).await;
    let retiring = manager.spaces.retire_space(&*manager, &moving, false);
    assert_eq!(retiring.await.unwrap(), Retirement::AfterMove);
    let restored = (manager.spaces)
        .abandon_move(&*manager, &selector, "the desk has the space", &ticket)
        .await
        .unwrap();
    assert!(!restored.contains_key(&fix.id), "{restored:?}");
    assert_eq!(kept_moves.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    let kept = space(&manager, &fix.id).await;
    let retiring = manager.spaces.retire_space(&*manager, &kept, false);

    assert!(matches!(retiring.await.unwrap(), Retirement::Retired(_)));
    assert!(manager.spaces.find_space(&fix.id).await.unwrap().is_none());
}

fn retired(retirement: Retirement) -> Retired {
    match retirement {
        Retirement::Retired(retired) => retired,
        Retirement::AfterMove => panic!("a move kept the copy"),
    }
}

async fn retiring_to_desk(delivered: Delivered) -> (Fixture, Repository) {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        let desk = shoal_protocol::hub::Member::unlisted("desk".to_owned().into());
        daemon.hub = Box::new(ListedOn(desk));
        daemon.relay = Box::new(KeepingCheckpoints(delivered.clone()));
        daemon.machines = Box::new(crate::stand_in::machines::Laptop);
    })
    .await;
    let repo = with_origin(&manager).await;
    (manager, repo)
}

async fn retire_changed(manager: &Fixture, fix: &Workspace) -> (Retired, crate::model::Checkpoint) {
    fs::write(fix.path.join("unpackaged.txt"), "work after the package").unwrap();
    let space = space(manager, &fix.id).await;
    let retired = retired(
        manager
            .spaces
            .retire_space(&**manager, &space, true)
            .await
            .unwrap(),
    );
    let removed = (manager.spaces.removed_spaces().await.unwrap().into_iter())
        .find(|removed| removed.space_id == fix.id)
        .unwrap();
    (retired, removed.worktree.unwrap().checkpoint)
}

#[tokio::test]
async fn a_changed_retired_workspace_hands_its_checkpoint_to_the_space_s_machine() {
    let delivered = Delivered::default();
    let (manager, repo) = retiring_to_desk(delivered.clone()).await;
    let fix = manager
        .create_workspace(repo.id.clone(), "fix".into(), None, None, None)
        .await
        .unwrap();

    let (retired, kept_here) = retire_changed(&manager, &fix).await;

    let handed_on = retired.handed_on.unwrap();
    assert_eq!(
        (handed_on.machine.as_str(), handed_on.checkpoint.get()),
        ("desk", 7)
    );
    let delivered = delivered.lock().unwrap();
    let [(machine, sent, bundle)] = delivered.as_slice() else {
        panic!("delivered {} checkpoints", delivered.len());
    };
    assert_eq!(machine, "desk");
    assert_eq!(sent.commit, kept_here.commit);
    assert!(
        sent.bundled && !bundle.is_empty(),
        "the unsaved file goes in a bundle"
    );
}

#[tokio::test]
async fn a_changed_retired_workspace_whose_work_reaches_no_machine_keeps_it_here() {
    let (manager, repo) = exporter().await;
    let fix = manager
        .create_workspace(repo.id.clone(), "fix".into(), None, None, None)
        .await
        .unwrap();

    let (retired, kept_here) = retire_changed(&manager, &fix).await;

    assert_eq!(retired.handed_on, None);
    assert_ne!(
        kept_here.commit, kept_here.head,
        "the record keeps the unsaved file"
    );
    let copy = format!("--copy {} --checkpoint {}", fix.id, kept_here.number);
    assert!(retired.opens.contains(&copy), "{}", retired.opens);
}

#[tokio::test]
async fn a_finished_move_tells_the_user_how_each_space_ended() {
    let manager = Fixture::new().await;
    let report = MoveReport {
        moved: Vec::new(),
        failed: vec![MoveFailure {
            id: "talk".into(),
            name: "talk".into(),
            error: "mini may already have it".into(),
        }],
    };
    let ended = Ended::Succeeded(Box::new(Outcome::Moved(report)));
    manager.spaces.tell_finished_move(&*manager, &ended).await;

    let alerts = manager.spaces.notifications.list(true, 10).await.unwrap();
    let [alert] = alerts.as_slice() else {
        panic!("expected one alert: {alerts:?}");
    };
    assert_eq!(alert.kind, AlertKind::MoveFinished);
    assert!(alert.message.contains("talk"), "{}", alert.message);
    assert!(
        alert.message.contains("mini may already have it"),
        "{}",
        alert.message
    );
}

#[tokio::test]
async fn a_copied_subtree_opens_as_copies_below_the_copies() {
    let (manager, repo) = exporter().await;
    let [worker, child, notes] = tree(&manager, &repo).await;
    let file = manager.root.path().join("copy.shoal");
    let selector = SpaceSelector::id(&worker);

    (manager
        .spaces
        .copy_space(&*manager, &selector, None, file.clone(), &Carrying::Subtree))
    .await
    .unwrap();
    let bytes = fs::read(file).unwrap();
    let other = manager.repository("other").await;
    let outside = manager.chat("outside", "chat", Some(&other), None).await;
    let refused = manager
        .import_file(Some(&repo), &bytes, Some(SpaceSelector::id(&outside.id)))
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("another repository"),
        "{refused:#}"
    );
    assert!(manager.spaces.removed_spaces().await.unwrap().is_empty());
    let imported = manager
        .import_file(Some(&repo), &bytes, Some(selector))
        .await
        .unwrap();
    assert_eq!(imported.restored.space.parent.as_ref().unwrap().id, worker);
    let opened = open_carried(&manager, imported).await;

    let [worker_copy, child_copy, notes_copy] = opened.try_into().unwrap();
    for (original, copy) in [
        (&worker, &worker_copy),
        (&child, &child_copy),
        (&notes, &notes_copy),
    ] {
        assert_ne!(original, copy);
        assert!(manager.spaces.find_space(original).await.unwrap().is_some());
    }
    let (copy, parent) = placed(&manager, &child_copy).await;
    assert_eq!(parent, Some(worker_copy.clone()));
    let (worker_copy, _) = placed(&manager, &worker_copy).await;
    let branch = worker_copy.branch().unwrap();
    assert_ne!(branch.as_str(), "worker");
    let base = format!("refs/heads/{branch}");
    assert_eq!(copy.checkout.base_ref(), Some(base.as_str()));
    assert_eq!(
        fs::read_to_string(copy.path.join("scratch")).unwrap(),
        "notes\n"
    );
    let chat = manager
        .spaces
        .find_space(&notes_copy)
        .await
        .unwrap()
        .unwrap();
    assert!(chat.worktree().is_none());
    assert_eq!(chat.parent.map(|parent| parent.id), Some(child_copy));
}

#[tokio::test]
async fn a_carried_space_that_cannot_go_refuses_before_anything_ends() {
    let (manager, repo) = exporter().await;
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let options = crate::protocol::CreationOptions {
        disposable: true,
        ..Default::default()
    };
    let scratch = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&worker.id),
            "scratch".into(),
            None,
            options,
        )
        .await
        .unwrap();
    let file = manager.root.path().join("worker.shoal");

    let (selector, all) = (SpaceSelector::id(&worker.id), UnsavedWork::All);
    let refused = manager
        .move_to_file(&selector, all, file.clone(), &Carrying::Subtree)
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("scratch"), "{error}");
    assert!(!file.exists());
    for kept in [&worker, &scratch] {
        assert!(
            manager
                .spaces
                .find_space(&kept.id)
                .await
                .unwrap()
                .is_some_and(|space| space.worktree().is_some())
        );
    }
}

fn move_to_desk(carrying: Carrying) -> crate::spaces::MovePacking {
    crate::spaces::MovePacking {
        unsaved: UnsavedWork::All,
        destination: MoveDestination::Machine(crate::transfer::MachineDestination {
            machine: "desk".into(),
            member: None,
            resume: true,
        }),
        carrying,
        again: false,
        ticket: MoveTicket::from("ticket".to_owned()),
    }
}

#[tokio::test]
async fn a_move_to_a_joined_machine_leaves_the_spaces_below_it_below_it() {
    let (manager, repo) = exporter().await;
    let top = manager.chat("top", "chat", Some(&repo), None).await;
    let worker = working_below(&manager, &repo, "worker", &top.id).await;
    let below = SpaceSelector::id(&worker.id);
    let child =
        (manager
            .spaces
            .create_child(&*manager, &below, "child".into(), None, Default::default()))
        .await
        .unwrap();
    let packing = move_to_desk(Carrying::Selected(Vec::new()));
    let ticket = packing.ticket.clone();

    manager
        .spaces
        .export_moving_space(&*manager, &below, packing)
        .await
        .unwrap();
    manager
        .spaces
        .end_moved_space(&*manager, &below, &ticket)
        .await
        .unwrap();

    assert!(
        manager
            .spaces
            .find_space(&worker.id)
            .await
            .unwrap()
            .is_none()
    );
    let id = child.id.clone();
    let parent = (manager.store)
        .read(move |db| crate::tree::parent_id(db.state(), &id))
        .await
        .unwrap();
    assert_eq!(parent, worker.id);
}

#[tokio::test]
async fn a_packed_move_blocks_label_edits_on_the_chat_and_carried_workspace_until_abandoned()
-> Result<()> {
    use shoal_protocol::{
        labels::{Change, Labels},
        protocol::SpaceChange,
        refusal::Reason,
    };

    let (manager, repo) = exporter().await;
    let chat = manager.chat("top", "chat", Some(&repo), None).await;
    let worker = working_below(&manager, &repo, "worker", &chat.id).await;
    let selector = SpaceSelector::id(&chat.id);
    let packing = move_to_desk(Carrying::Subtree);
    let ticket = packing.ticket.clone();
    let labels = Change {
        add: Labels::from(["benchmark".into()]),
        ..Default::default()
    };
    let edit_space = async |id: &SpaceId| {
        let change = SpaceChange {
            labels: labels.clone(),
            ..Default::default()
        };
        manager
            .spaces
            .set_space(&*manager, Caller::root(), &SpaceSelector::id(id), change)
            .await
    };
    let edit_tree = || {
        manager
            .spaces
            .edit_worktree_labels(worker.repository.worktree.id.clone(), labels.clone())
    };

    manager
        .spaces
        .export_moving_space(&*manager, &selector, packing)
        .await?;
    for error in [
        edit_space(&chat.id).await.unwrap_err(),
        edit_space(&worker.id).await.unwrap_err(),
        edit_tree().await.unwrap_err(),
    ] {
        assert_eq!(
            Reason::of(&error),
            Some(Reason::MoveInProgress),
            "{error:#}"
        );
    }
    manager
        .spaces
        .abandon_move(&*manager, &selector, "refused", &ticket)
        .await?;
    edit_space(&chat.id).await?;
    edit_tree().await?;
    Ok(())
}

#[tokio::test]
async fn a_moving_space_carries_its_threads_and_refuses_their_changes_until_it_ends_here()
-> Result<()> {
    use shoal_protocol::refusal::Reason;
    use shoal_protocol::threads::{NewPost, ThreadNumber};

    let (manager, repo) = exporter().await;
    let chat = manager.chat("top", "chat", Some(&repo), None).await;
    let asked = manager.ask(&chat.id, "Which database?").await;
    manager.answer(asked.number, "SQLite").await;
    let selector = SpaceSelector::id(&chat.id);
    let packing = move_to_desk(Carrying::Subtree);
    let ticket = packing.ticket.clone();
    let post = || {
        let post = NewPost {
            text: "With WAL?".into(),
            ..NewPost::default()
        };
        let number = ThreadNumber::Full(asked.number);
        (manager.coordination).post_to_thread(
            &*manager,
            Caller::root(),
            number,
            post,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &shoal_protocol::references::WrittenIn::HERE,
        )
    };

    let exported = (manager.spaces)
        .export_moving_space(&*manager, &selector, packing)
        .await?;
    let refused = post().await.unwrap_err();
    (manager.spaces)
        .end_moved_space(&*manager, &selector, &ticket)
        .await?;

    assert_eq!(exported.manifest.space.threads.len(), 1);
    assert_eq!(
        Reason::of(&refused),
        Some(Reason::MoveInProgress),
        "{refused:#}"
    );
    let state = manager.store.state();
    let number = asked.number;
    let numbered = shoal_store::thread_numbers::numbered(&state, number.space, number.item);
    assert!(numbered.is_none(), "{numbered:?}");
    Ok(())
}

#[tokio::test]
async fn a_moved_space_s_staged_package_goes_once_the_space_ends_here() {
    let (manager, repo) = exporter().await;
    let worker = (manager.create_workspace(&repo.id, "worker".into(), None, None, None))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&worker.id);
    let packing = move_to_desk(Carrying::Selected(Vec::new()));
    let ticket = packing.ticket.clone();
    (manager.spaces)
        .export_moving_space(&*manager, &selector, packing)
        .await
        .unwrap();
    let staged = manager.spaces.staged_package(&worker.id);
    assert!(staged.exists());

    (manager.spaces)
        .end_moved_space(&*manager, &selector, &ticket)
        .await
        .unwrap();

    assert!(!staged.exists());
}

#[tokio::test]
async fn a_space_left_detached_links_again_once_no_move_takes_its_parent() {
    let (manager, repo) = exporter().await;
    let worker = (manager.create_workspace(&repo.id, "worker".into(), None, None, None))
        .await
        .unwrap();
    let below = SpaceSelector::id(&worker.id);
    let child =
        (manager
            .spaces
            .create_child(&*manager, &below, "child".into(), None, Default::default()))
        .await
        .unwrap();
    let parent = async || {
        let id = child.id.clone();
        (manager.store)
            .read(move |db| crate::tree::parent_id(db.state(), &id))
            .await
            .unwrap()
    };
    let moving = manager.spaces.space(&below).await.unwrap();
    manager.spaces.detach_behind(&moving, &[]).await.unwrap();
    assert_eq!(parent().await, shoal_ids::space_ids::SpaceId::root());

    manager
        .spaces
        .finish_interrupted_moves(&*manager)
        .await
        .unwrap();

    assert_eq!(parent().await, worker.id);
}

#[tokio::test]
async fn a_selection_moves_nothing_while_a_removal_holds_the_space_above() {
    let (manager, repo) = exporter().await;
    let top = manager.chat("top", "chat", Some(&repo), None).await;
    let worker = working_below(&manager, &repo, "worker", &top.id).await;
    let below = SpaceSelector::id(&worker.id);
    let child =
        (manager
            .spaces
            .create_child(&*manager, &below, "child".into(), None, Default::default()))
        .await
        .unwrap();
    let _removing = manager.spaces.space_removals.reserve(&top.id).unwrap();

    let (file, carrying) = (
        manager.root.path().join("worker.shoal"),
        Carrying::Selected(Vec::new()),
    );
    let refused = manager
        .move_to_file(&below, UnsavedWork::All, file, &carrying)
        .await;

    assert!(refused.is_err());
    assert!(
        manager
            .spaces
            .find_space(&worker.id)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(placed(&manager, &child.id).await.1, Some(worker.id));
}

#[tokio::test]
async fn a_copy_carries_a_disposable_workspace_below_it() {
    let (manager, repo) = exporter().await;
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&worker.id);
    let options = crate::protocol::CreationOptions {
        disposable: true,
        ..Default::default()
    };
    let scratch =
        (manager
            .spaces
            .create_child(&*manager, &selector, "scratch".into(), None, options))
        .await
        .unwrap();
    let file = manager.root.path().join("copy.shoal");

    (manager
        .spaces
        .copy_space(&*manager, &selector, None, file.clone(), &Carrying::Subtree))
    .await
    .unwrap();

    let import = Import::read(&mut &fs::read(&file).unwrap()[..]).unwrap();
    let carried: Vec<&SpaceId> = (import.manifest.carried.iter())
        .map(|carried| &carried.space.record.space_id)
        .collect();
    assert_eq!(carried, [&scratch.id]);
    assert!(
        manager
            .spaces
            .find_space(&scratch.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_copy_of_an_earlier_checkpoint_marks_its_sessions_newer() {
    let (manager, repo) = exporter().await;
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let first = manager
        .spaces
        .take_checkpoint(&*manager, &SpaceSelector::id(&workspace.id), None)
        .await
        .unwrap();
    fs::write(workspace.path.join("later"), "later\n").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("topic.shoal");

    let exported = manager
        .spaces
        .copy_space(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Some(first.number),
            file.clone(),
            &Carrying::Subtree,
        )
        .await
        .unwrap();
    assert_eq!(
        exported.manifest.copy,
        Some(Copied {
            earlier_files: true,
            held_elsewhere: false,
        })
    );
    let restored = import(&manager, &repo, &fs::read(&file).unwrap()).await;
    assert!(
        !restored
            .space
            .worktree()
            .unwrap()
            .path
            .join("later")
            .exists()
    );
    assert!(
        manager
            .spaces
            .copy_space(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                Some(99.into()),
                directory.path().join("missing.shoal"),
                &Carrying::Subtree
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_removed_workspace_has_nothing_to_copy() {
    let (manager, repo) = exporter().await;
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let refused = manager
        .spaces
        .copy_space(
            &*manager,
            &manager.named("topic").await,
            None,
            directory.path().join("topic.shoal"),
            &Carrying::Subtree,
        )
        .await
        .unwrap_err();
    assert!(
        format!("{refused:#}").contains("was removed"),
        "{refused:#}"
    );
}

#[tokio::test]
async fn concurrent_imports_of_a_copy_take_branches_of_their_own() {
    let (manager, repo) = exporter().await;
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("topic.shoal");
    manager
        .spaces
        .copy_space(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            None,
            file.clone(),
            &Carrying::Subtree,
        )
        .await
        .unwrap();
    let bytes = fs::read(&file).unwrap();

    let (first, second) = tokio::join!(
        import_here(&manager, &repo, &bytes),
        import_here(&manager, &repo, &bytes)
    );
    let mut branches = [first, second].map(|restored| {
        restored
            .space
            .worktree()
            .unwrap()
            .branch()
            .cloned()
            .unwrap()
    });
    branches.sort();
    assert_eq!(branches, ["topic-2", "topic-3"]);
}

#[tokio::test]
async fn a_disposable_chat_is_refused_before_it_ends() {
    let (manager, repo) = exporter().await;
    let scratch = manager.disposable_chat("scratch", Some(&repo), None).await;
    manager.run_agent(&scratch.id).await;
    let file = manager.root.path().join("scratch.shoal");

    let selector = SpaceSelector::id(&scratch.id);
    let refused = (manager.move_to_file(
        &selector,
        UnsavedWork::All,
        file.clone(),
        &Carrying::Subtree,
    ))
    .await
    .unwrap_err();

    assert!(format!("{refused:#}").contains("disposable"), "{refused:#}");
    assert!(!file.exists());
    assert!(
        manager
            .spaces
            .find_space(&scratch.id)
            .await
            .unwrap()
            .is_some()
    );
}

async fn discards_cut_off(queued: bool) -> (Fixture, crate::model::Space, Result<()>) {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        supplied.alone();
        if queued {
            supplied.queue_records = Box::new(crate::stand_in::queue_records::Launching);
        }
    })
    .await;
    let chat = manager.chat("cut-off", "chat", None, None).await;
    let discarded = manager
        .spaces
        .discard_cut_off_pooled(&*manager, &chat.id)
        .await;
    (manager, chat, discarded)
}

#[tokio::test]
async fn a_cut_off_space_whose_agent_was_queued_since_stays() {
    let (manager, chat, discarded) = discards_cut_off(true).await;
    let error = format!("{:#}", discarded.unwrap_err());
    assert!(error.contains("the space stays"), "{error}");
    assert!(manager.spaces.find_space(&chat.id).await.unwrap().is_some());
}

#[tokio::test]
async fn a_cut_off_space_without_an_agent_is_discarded() {
    let (manager, chat, discarded) = discards_cut_off(false).await;
    discarded.unwrap();
    assert!(manager.spaces.find_space(&chat.id).await.unwrap().is_none());
}

#[tokio::test]
async fn a_move_carries_a_child_whose_setup_failed() {
    let (manager, repo) = exporter().await;
    let [worker, child, _] = tree(&manager, &repo).await;
    manager
        .spaces
        .set_state(&child, crate::state::WorkspaceState::Failed, None)
        .await
        .unwrap();
    let file = manager.root.path().join("worker.shoal");
    export(&manager, "worker", &file).await.unwrap();
    for id in [worker, child] {
        assert!(
            manager.spaces.find_space(&id).await.unwrap().is_none(),
            "{id}"
        );
    }
}

fn branches(repo: &Repository) -> Vec<String> {
    let listed = git(&repo.path, &["branch", "--format=%(refname:short)"]);
    let mut branches: Vec<String> = listed.lines().map(str::to_owned).collect();
    branches.sort();
    branches
}

#[tokio::test]
async fn an_imported_copy_of_a_disposable_workspace_makes_one_branch_its_removal_deletes() {
    let (manager, repo) = exporter().await;
    let options = crate::protocol::CreationOptions {
        disposable: true,
        ..Default::default()
    };
    let new = crate::workspace::NewWorkspace {
        options,
        ..Default::default()
    };
    let scratch = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "scratch".into(), None, new)
        .await
        .unwrap();
    let file = manager.root.path().join("copy.shoal");
    let selector = SpaceSelector::id(&scratch.id);
    (manager
        .spaces
        .copy_space(&*manager, &selector, None, file.clone(), &Carrying::Subtree))
    .await
    .unwrap();
    let before = branches(&repo);

    let copy = import_here(&manager, &repo, &fs::read(file).unwrap()).await;

    assert!(copy.space.disposable);
    let mut made = before.clone();
    made.push("scratch-2".into());
    made.sort();
    assert_eq!(branches(&repo), made);
    (manager.spaces.remove_selected(
        &*manager,
        &SpaceSelector::id(&copy.space.id),
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    assert_eq!(branches(&repo), before);
}

#[tokio::test]
async fn a_package_carries_the_acp_session_file_of_its_own_space_only() {
    let manager = Fixture::new().await;
    let text = "[agents.profiles.mock]\ncommand = ['mock-acp']\ntransport = 'acp'\n";
    crate::stand_in::configure(&manager, text).await;
    let repo = manager.repository("repo").await;
    let mut copied = None;
    for name in ["copied", "other"] {
        let chat = manager.chat(name, "chat", Some(&repo), None).await;
        manager.run_named_agent(&chat.id, "mock").await;
        manager.report_session(&chat.id, "ses_1");
        let sessions = manager.paths.acp_sessions(&chat.id);
        fs::create_dir_all(&sessions).unwrap();
        fs::write(sessions.join("ses_1.jsonl"), format!("{name}\n")).unwrap();
        copied.get_or_insert(chat.id);
    }
    let copied = copied.unwrap();
    let file = manager.root.path().join("copied.shoal");

    let selector = SpaceSelector::id(&copied);
    let exported = manager
        .spaces
        .copy_space(&*manager, &selector, None, file.clone(), &Carrying::Subtree)
        .await
        .unwrap();

    let files = &exported.manifest.session_files;
    let packaged: Vec<_> = (files.iter())
        .map(|packaged| (&packaged.space, packaged.file.path.as_path()))
        .collect();
    let expected = [(&copied, Path::new("ses_1.jsonl"))];
    assert_eq!(packaged, expected, "{:?}", exported.warnings);
    let mut input = &fs::read(&file).unwrap()[..];
    let import = Import::read(&mut input).unwrap();
    let carried = fs::read_to_string(import.sessions[0].contents.path()).unwrap();
    assert_eq!(carried, "copied\n");
}

fn last_session(agent: &str, session: &str) -> crate::execution::recovery::SavedEntry {
    use crate::execution::recovery::{Record, RecordExt as _, Restorer, SavedValue, Stage};
    let tracked = shoal_protocol::executions::TrackedAgent::named(agent);
    let mut record = Record::new(&tracked, None, Stage::Stopped, None);
    record.session = Some(session.into());
    let execution = shoal_ids::execution_ids::ExecutionId::generate();
    let last = record.into_last_session(execution.clone(), None);
    crate::execution::recovery::SavedEntry {
        execution,
        saved_at: crate::time::UnixTime::from_seconds(1),
        restorer: Restorer::User,
        claimed: false,
        value: SavedValue::LastSession(Box::new(last)),
    }
}

#[tokio::test]
async fn a_removed_spaces_package_carries_its_acp_session_file() {
    let manager = Fixture::new().await;
    let text = "[agents.profiles.mock]\ncommand = ['mock-acp']\ntransport = 'acp'\n";
    crate::stand_in::configure(&manager, text).await;
    let repo = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repo), None).await;
    manager.save_entry(&chat.id, last_session("mock", "ses_1"));
    let sessions = manager.paths.acp_sessions(&chat.id);
    fs::create_dir_all(&sessions).unwrap();
    fs::write(sessions.join("ses_1.jsonl"), "talk\n").unwrap();
    (manager.spaces.remove_selected(
        &*manager,
        &SpaceSelector::id(&chat.id),
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let file = manager.root.path().join("talk.shoal");

    let exported = export_removed(&manager, &chat.id, &file).await.unwrap();

    let files = &exported.manifest.session_files;
    let packaged: Vec<_> = (files.iter())
        .map(|packaged| packaged.file.path.as_path())
        .collect();
    assert_eq!(
        packaged,
        [Path::new("ses_1.jsonl")],
        "{:?}",
        exported.warnings
    );
}
