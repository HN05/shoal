use crate::git;
use crate::model::CheckpointCause;
use crate::model::Workspace;
use crate::stand_in;
use crate::state::WorkspaceState;
use crate::workspace::checkpoints::*;
use shoal_core::test_support::{commit, git, repository};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use std::fs;

struct Fixture {
    manager: stand_in::Fixture,
    checkout: std::path::PathBuf,
    workspace: Workspace,
}

impl Fixture {
    async fn new() -> Self {
        let manager = stand_in::Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
            daemon.alone();
            daemon.coordination.turn_records =
                Box::new(crate::stand_in::coordination::turn_records::Idle);
        })
        .await;
        let root = &manager.root;
        let checkout = repository(root.path(), "repo");
        let repo = manager
            .register_repository(checkout.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        let workspace = manager
            .create_workspace(&repo.id, "topic".into(), None, None, None)
            .await
            .unwrap();
        Self {
            manager,
            checkout,
            workspace,
        }
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.workspace.path.join(file), contents).unwrap();
    }

    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.workspace.path.join(file)).ok()
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.workspace.path, args)
    }

    async fn set_expiry(&self, number: CheckpointNumber, expires_at: crate::time::UnixTime) {
        let id = self.workspace.repository.worktree.id.clone();
        self.manager
            .store
            .write(move |tx| {
                let checkpoint = rows::get(&tx.state(), &id, number).context("no checkpoint")?;
                rows::put(
                    tx,
                    &Checkpoint {
                        expires_at,
                        ..checkpoint
                    },
                );
                Ok(())
            })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn checkpoints_keep_head_and_unsaved_files_and_only_manual_ones_repeat() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    f.write("scratch", "notes\n");
    let first = manager
        .spaces
        .take_checkpoint(
            &**manager,
            &manager.named("topic").await,
            Some("before the change".into()),
        )
        .await
        .unwrap();
    assert_eq!(first.number, 1);
    assert_eq!(first.branch, Some("topic".into()));
    assert_eq!(first.head, f.git(&["rev-parse", "HEAD"]).trim());
    assert_eq!(
        git(&f.checkout, &["show", &format!("{}:scratch", first.commit)]),
        "notes\n"
    );
    assert_eq!(
        f.git(&["status", "--porcelain"]),
        "?? scratch\n",
        "the worktree is untouched"
    );

    // A manual checkpoint repeats an unchanged state; an automatic one
    // extends the latest unexpired one instead.
    let second = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    assert_eq!(second.number, 2);
    f.set_expiry(2.into(), crate::time::UnixTime::from_seconds(1))
        .await;
    manager
        .spaces
        .checkpoint_after_agent(&**manager, &f.workspace.id)
        .await;
    let numbers = async || {
        manager
            .spaces
            .checkpoints(&manager.named("topic").await, None)
            .await
            .unwrap()
            .unwrap()
            .iter()
            .map(|checkpoint| checkpoint.number)
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers().await, [1], "checkpoint 2 expired");
    f.write("scratch", "more notes\n");
    manager
        .spaces
        .checkpoint_after_agent(&**manager, &f.workspace.id)
        .await;
    manager
        .spaces
        .checkpoint_after_agent(&**manager, &f.workspace.id)
        .await;
    assert_eq!(numbers().await, [1, 3]);
    let listed = manager
        .spaces
        .checkpoints(&manager.named("topic").await, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listed[1].cause, CheckpointCause::AgentStopped);
    assert!(
        manager
            .spaces
            .checkpoints(&manager.named("missing").await, None)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn the_archive_limit_caps_only_an_agents_checkpoint() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    crate::stand_in::configure(manager, "[cleanup.restore]\narchive_max_mb = 0\n").await;
    f.write("scratch", "notes\n");
    let head = f.git(&["rev-parse", "HEAD"]);
    let requested = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    assert!(!requested.files_omitted);

    manager
        .spaces
        .checkpoint_after_agent(&**manager, &f.workspace.id)
        .await;
    let id = f.workspace.repository.worktree.id.clone();
    let agents = (manager.store.read(move |db| latest(db, &id)).await)
        .unwrap()
        .unwrap();
    assert_eq!(agents.cause, CheckpointCause::AgentStopped);
    assert!(agents.files_omitted);
    assert_eq!(agents.commit, head.trim());

    // A restore keeps the state it replaces whatever its size.
    f.write("scratch", "more notes\n");
    let restored = manager
        .spaces
        .restore_checkpoint(
            &**manager,
            &manager.named("topic").await,
            requested.number,
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(!restored.replaced.files_omitted);
    assert_eq!(f.read("scratch").as_deref(), Some("notes\n"));
    assert_eq!(
        git(
            &f.checkout,
            &["show", &format!("{}:scratch", restored.replaced.commit)]
        ),
        "more notes\n"
    );

    // No checkpoint keeps the files of a nested repository.
    repository(&f.workspace.path, "nested");
    let nested = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    assert!(nested.files_omitted);
    assert_eq!(nested.commit, head.trim());
}

#[tokio::test]
async fn listings_come_in_pages_that_fit_a_protocol_frame() {
    let f = Fixture::new().await;
    let long = "n".repeat(shoal_core::worktree_names::CHECKPOINT_NAME_CHARS + 1);
    f.manager
        .spaces
        .take_checkpoint(&*f.manager, &f.manager.named("topic").await, Some(long))
        .await
        .unwrap_err();
    let checkpoint = f
        .manager
        .spaces
        .take_checkpoint(
            &*f.manager,
            &f.manager.named("topic").await,
            Some("n".repeat(shoal_core::worktree_names::CHECKPOINT_NAME_CHARS)),
        )
        .await
        .unwrap();
    let record = checkpoint.clone();
    f.manager
        .store
        .write(move |tx| {
            for _ in 0..300 {
                insert_numbered(tx, &record);
            }
            Ok(())
        })
        .await
        .unwrap();
    let mut numbers = Vec::new();
    let mut after = None;
    loop {
        let page = f
            .manager
            .spaces
            .checkpoints(&f.manager.named("topic").await, after)
            .await
            .unwrap()
            .unwrap();
        let Some(last) = page.last() else { break };
        let size = serde_json::to_vec(&page).unwrap().len();
        assert!(size <= PAGE_BYTES, "{size} bytes");
        after = Some(last.number);
        numbers.extend(page.iter().map(|c| c.number));
    }
    assert_eq!(numbers, (1..=301).collect::<Vec<_>>());
}

#[tokio::test]
async fn agents_leave_no_checkpoint_while_another_lifecycle_operation_runs() {
    let f = Fixture::new().await;
    let _held = f
        .manager
        .spaces
        .reserve_lifecycle(&f.workspace.id, WorkspaceState::Removing)
        .await
        .unwrap();
    f.manager
        .spaces
        .checkpoint_after_agent(&*f.manager, &f.workspace.id)
        .await;
    f.manager
        .spaces
        .take_checkpoint(&*f.manager, &f.manager.named("topic").await, None)
        .await
        .unwrap_err();
    assert!(
        f.manager
            .spaces
            .checkpoints(&f.manager.named("topic").await, None)
            .await
            .unwrap()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn numbers_are_never_reused_after_checkpoints_expire() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    let second = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    f.set_expiry(second.number, crate::time::UnixTime::from_seconds(0))
        .await;
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    let third = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    assert_eq!(third.number, 3);
    manager
        .spaces
        .restore_checkpoint(
            &**manager,
            &manager.named("topic").await,
            second.number,
            Caller::root(),
        )
        .await
        .unwrap_err();
}

#[tokio::test]
async fn restore_returns_to_a_checkpoint_after_keeping_the_current_state() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    f.write("tracked", "checkpointed\n");
    f.write("scratch", "notes\n");
    let checkpoint = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    let status = f.git(&["status", "--porcelain"]);

    f.write("work", "work\n");
    commit(&f.workspace.path, "work");
    let later = f.git(&["rev-parse", "HEAD"]);
    f.write("tracked", "later\n");
    fs::remove_file(f.workspace.path.join("scratch")).unwrap();
    f.write("untracked", "later\n");
    let later_status = f.git(&["status", "--porcelain"]);

    let restored = manager
        .spaces
        .restore_checkpoint(
            &**manager,
            &manager.named("topic").await,
            checkpoint.number,
            Caller::root(),
        )
        .await
        .unwrap();
    assert_eq!(restored.checkpoint, checkpoint);
    assert_eq!(restored.replaced.cause, CheckpointCause::Restore);
    assert_eq!(restored.workspace.state, WorkspaceState::Ready);
    assert_eq!(f.git(&["branch", "--show-current"]), "topic\n");
    assert_eq!(f.git(&["rev-parse", "HEAD"]).trim(), checkpoint.head);
    assert_eq!(f.git(&["status", "--porcelain"]), status);
    assert_eq!(f.read("scratch").as_deref(), Some("notes\n"));
    assert_eq!(f.read("untracked"), None);

    // The replaced state is a checkpoint like any other.
    manager
        .spaces
        .restore_checkpoint(
            &**manager,
            &manager.named("topic").await,
            restored.replaced.number,
            Caller::root(),
        )
        .await
        .unwrap();
    assert_eq!(f.git(&["rev-parse", "HEAD"]), later);
    assert_eq!(f.git(&["status", "--porcelain"]), later_status);
    assert_eq!(f.read("untracked").as_deref(), Some("later\n"));

    manager
        .spaces
        .restore_checkpoint(
            &**manager,
            &manager.named("topic").await,
            99.into(),
            Caller::root(),
        )
        .await
        .unwrap_err();
}

#[tokio::test]
async fn expiry_deletes_expired_and_unowned_checkpoints_and_adopts_removal_refs() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    f.write("scratch", "notes\n");
    let first = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    f.write("scratch", "more notes\n");
    let second = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();

    // An expired checkpoint goes with its ref.
    f.set_expiry(first.number, crate::time::UnixTime::from_seconds(0))
        .await;
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    let kept = [git::checkpoint::reference(&second.commit)];
    assert_eq!(checkpoint_refs(&f.checkout), kept);

    // A workspace that is gone without a removal record owns nothing.
    let id = f.workspace.id.clone();
    manager
        .store
        .write(move |db| shoal_store::test_support::seeds::forget_space(db, &id))
        .await
        .unwrap();
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    assert!(checkpoint_refs(&f.checkout).is_empty());
    let id = f.workspace.repository.worktree.id.clone();
    let left = manager
        .store
        .write(move |db| worktree_checkpoints(&db.read(), &id))
        .await
        .unwrap();
    assert!(left.is_empty());
}

#[tokio::test]
async fn expiry_prunes_the_objects_of_deleted_checkpoints_as_gc_would() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    git(&f.checkout, &["config", "gc.pruneExpire", "1.hour.ago"]);
    f.write("scratch", "expired notes\n");
    let expired = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    let objects = f.checkout.join(".git/objects");
    let loose = |id: &str| objects.join(&id[..2]).join(&id[2..]);
    let commit = expired.commit.as_str();
    let kept = git(
        &f.checkout,
        &[
            "rev-parse",
            commit,
            &format!("{commit}^{{tree}}"),
            &format!("{commit}:scratch"),
        ],
    );
    let kept: Vec<_> = kept.lines().map(loose).collect();
    // Written before gc.pruneExpire, unlike an unreachable object written
    // since; Git also keeps what a recent object reaches.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
    for object in &kept {
        fs::File::open(object).unwrap().set_modified(old).unwrap();
    }
    f.write("fresh", "fresh\n");
    let fresh = loose(f.git(&["hash-object", "-w", "fresh"]).trim());

    f.set_expiry(expired.number, crate::time::UnixTime::from_seconds(0))
        .await;
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    assert!(checkpoint_refs(&f.checkout).is_empty());
    assert!(kept.iter().all(|object| !object.exists()));
    assert!(fresh.exists());
}

#[tokio::test]
async fn a_starting_checkpoint_outlives_its_expiry_while_its_workspace_exists() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    f.write("scratch", "notes\n");
    let start = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    let later = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    let (id, number) = (f.workspace.id.clone(), start.number);
    manager
        .store
        .write(move |db| {
            let copy = shoal_store::workspace_records::StoredCopy {
                from: "removed".into(),
                checkpoint: None,
                starting_checkpoint: number,
                index: String::new(),
            };
            crate::workspace::record::update(db, &id, |stored| stored.copy = Some(copy))?;
            Ok(())
        })
        .await
        .unwrap();
    f.set_expiry(start.number, crate::time::UnixTime::from_seconds(1))
        .await;
    f.set_expiry(later.number, crate::time::UnixTime::from_seconds(1))
        .await;
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    let listed = manager
        .spaces
        .checkpoints(&manager.named("topic").await, None)
        .await
        .unwrap()
        .unwrap();
    let numbers: Vec<_> = listed.iter().map(|checkpoint| checkpoint.number).collect();
    assert_eq!(numbers, [start.number]);
    assert_eq!(
        checkpoint_refs(&f.checkout),
        [git::checkpoint::reference(&start.commit)]
    );
    let copied = manager
        .spaces
        .workspace(&manager.named("topic").await)
        .await
        .unwrap()
        .repository
        .worktree
        .copied_from
        .unwrap();
    assert_eq!(copied.workspace, None, "the source is gone");
    assert_eq!(copied.starting_checkpoint, start.number);
    assert_eq!(
        (copied.head, copied.commit),
        (start.head.clone(), start.commit.clone())
    );
}

/// Sorted.
fn checkpoint_refs(repo: &std::path::Path) -> Vec<String> {
    let mut refs: Vec<String> = git(
        repo,
        &["for-each-ref", "--format=%(refname)", "refs/shoal/"],
    )
    .lines()
    .map(str::to_owned)
    .collect();
    refs.sort();
    refs
}

#[tokio::test]
async fn restore_refuses_what_it_would_lose_or_disturb() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    let checkpoint = manager
        .spaces
        .take_checkpoint(&**manager, &manager.named("topic").await, None)
        .await
        .unwrap();
    let refused = async |own: &crate::scope::Caller| {
        manager
            .spaces
            .restore_checkpoint(
                &**manager,
                &manager.named("topic").await,
                checkpoint.number,
                own,
            )
            .await
            .unwrap_err();
        let workspace = manager
            .spaces
            .workspace(&manager.named("topic").await)
            .await
            .unwrap();
        assert_eq!(workspace.state, WorkspaceState::Ready);
    };

    // Another execution runs; the caller's own does not count.
    let agent = manager.run_agent(&f.workspace.id).await;
    refused(crate::scope::Caller::root()).await;
    let own = crate::scope::Caller {
        space_id: f.workspace.id.clone(),
        execution: Some(shoal_coordination::scope::ScopedExecution {
            id: agent,
            kind: shoal_protocol::executions::ExecutionKind::Command,
            agent_execution: None,
        }),
        granted: None,
        access: shoal_daemon_base::callers::Access::Full,
        vouched: None,
        device: None,
    };
    manager
        .spaces
        .restore_checkpoint(
            &**manager,
            &manager.named("topic").await,
            checkpoint.number,
            &own,
        )
        .await
        .unwrap();

    // Unsaved files no checkpoint can keep.
    repository(&f.workspace.path, "nested");
    refused(&own).await;
    fs::remove_dir_all(f.workspace.path.join("nested")).unwrap();

    // A Git operation under way.
    let git_dir = f.git(&["rev-parse", "--absolute-git-dir"]);
    let merge_head = std::path::Path::new(git_dir.trim()).join("MERGE_HEAD");
    fs::write(&merge_head, format!("{}\n", checkpoint.head)).unwrap();
    refused(&own).await;
    fs::remove_file(merge_head).unwrap();

    // Another branch.
    f.git(&["switch", "-q", "-c", "other"]);
    refused(&own).await;
}

/// The edits the agent of `f`'s workspace makes, as its tools report
/// them.
struct Edits<'a> {
    f: &'a Fixture,
    agent: crate::scope::Caller,
}

impl Edits<'_> {
    /// A request thread the agent opens.
    async fn thread(&self, name: &str) -> shoal_protocol::threads::Thread {
        use shoal_protocol::threads::{ThreadKind, ThreadOpening};
        let opened = (self.f.manager).coordination.open_thread(
            &*self.f.manager,
            &self.agent,
            ThreadOpening::named(name),
            Some(ThreadKind::Request),
            None,
        );
        opened.await.unwrap()
    }

    /// Send the agent's edits from now on to `thread`, or to none.
    async fn switch(&self, thread: Option<&shoal_protocol::threads::Thread>) {
        use shoal_protocol::{space_names::SpaceSelector, threads::ThreadNumber};
        let number = thread.map(|thread| ThreadNumber::Full(thread.number));
        let own = SpaceSelector::id(&self.f.workspace.id);
        let switched =
            self.f
                .manager
                .coordination
                .switch_thread(&*self.f.manager, &self.agent, &own, number);
        switched.await.unwrap();
    }

    /// An edit tool's write of `contents` to `path`, whose hunks it reports.
    async fn edit(&self, path: &str, before: &str, contents: &str) {
        use shoal_protocol::edits::ToolEdit;
        self.f.write(path, contents);
        let hunks = shoal_protocol::edits::diff(before, contents);
        let path = self.f.workspace.path.join(path);
        let edit = ToolEdit::Edited { path, hunks };
        let recorded =
            (self.f.manager.coordination).record_tool_edit(&*self.f.manager, &self.agent, edit);
        recorded.await.unwrap();
    }

    /// Every edit recorded, as `number author kind path:lines`.
    async fn recorded(&self) -> Vec<String> {
        use shoal_coordination::edits::records;
        let edits = (self.f.manager.store).read(records::every).await.unwrap();
        (edits.iter())
            .map(|edit| {
                let (number, author, kind) = (edit.number, edit.author, edit.kind);
                format!("{number} {author} {kind} {}", edit.latest)
            })
            .collect()
    }
}

#[tokio::test]
async fn an_edit_in_no_thread_expires_as_checkpoints_do() {
    let f = Fixture::new().await;
    let edits = Edits {
        f: &f,
        agent: crate::scope::Caller::of_space(f.workspace.id.clone()),
    };
    let thread = edits.thread("Keep it").await;
    f.write("lib.rs", "a\n");
    edits.switch(Some(&thread)).await;
    edits.edit("lib.rs", "a\n", "a\nb\n").await;
    edits.switch(None).await;
    edits.edit("lib.rs", "a\nb\n", "a\nb\nc\n").await;
    let id = f.workspace.id.clone();
    (f.manager.store)
        .write(move |tx| {
            let long_ago = crate::time::UnixTime::from_seconds(0);
            shoal_coordination::edits::records::backdate(tx, &id, long_ago)
        })
        .await
        .unwrap();
    f.manager
        .spaces
        .expire_checkpoints(&*f.manager)
        .await
        .unwrap();
    assert_eq!(edits.recorded().await, ["1 agent text lib.rs:2"]);
}

impl Fixture {
    async fn expire_scratch(&self) -> std::path::PathBuf {
        self.write("scratch", "old notes\n");
        let manager = &self.manager;
        let checkpoint = manager
            .spaces
            .take_checkpoint(&**manager, &manager.named("topic").await, None)
            .await
            .unwrap();
        self.set_expiry(checkpoint.number, UnixTime::from_seconds(0))
            .await;
        let id = checkpoint.commit.as_str();
        let object = self
            .checkout
            .join(".git/objects")
            .join(&id[..2])
            .join(&id[2..]);
        fs::File::open(&object)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        object
    }
}

#[tokio::test]
async fn never_keeps_old_loose_objects_after_ref_expiry() {
    let f = Fixture::new().await;
    git(&f.checkout, &["config", "gc.pruneExpire", "never"]);
    let object = f.expire_scratch().await;
    f.manager
        .spaces
        .expire_checkpoints(&*f.manager)
        .await
        .unwrap();
    assert!(checkpoint_refs(&f.checkout).is_empty());
    assert!(object.exists(), "{object:?}");
}

#[tokio::test]
async fn checkpoint_interrupts_a_stalled_prune_and_cleanup_retries_without_more_expiry() {
    use shoal_protocol::profile::{self, Kind};
    use std::time::Duration;

    let f = Fixture::new().await;
    let object = f.expire_scratch().await;
    let manager = &f.manager;
    let id = f.workspace.repository_id();
    git(
        &f.checkout,
        &[
            "config",
            "gc.recentObjectsHook",
            "kill -STOP \"$PPID\" && echo \"$PPID\" > prune-stopped",
        ],
    );
    f.write("scratch", "new notes\n");
    let work = async {
        while !f.checkout.join("prune-stopped").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let gates = &manager.spaces.gates;
        assert!(gates.try_lock_git(id).is_none());
        assert!(gates.try_lock_fetch(id).is_none());
        let (git, refs) = tokio::join!(
            profile::within(&None, gates.lock_git(id)),
            profile::within(&None, gates.lock_checkpoints())
        );
        eprintln!(
            "Git wait {:?}, checkpoints wait {:?}",
            git.1.total(Kind::GateWait),
            refs.1.total(Kind::GateWait)
        );
        drop((git, refs));
        manager
            .spaces
            .take_checkpoint(&**manager, &manager.named("topic").await, None)
            .await
            .unwrap()
    };
    let (expiry, saved) = tokio::time::timeout(Duration::from_secs(90), async {
        tokio::join!(manager.spaces.expire_checkpoints(&**manager), work)
    })
    .await
    .unwrap();
    expiry.unwrap();
    assert!(object.exists(), "{object:?}");
    git(&f.checkout, &["config", "--unset", "gc.recentObjectsHook"]);
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    assert!(!object.exists(), "{object:?}");
    assert_eq!(
        f.git(&["show", &format!("{}:scratch", saved.commit)])
            .trim(),
        "new notes"
    );
}

#[tokio::test]
async fn an_in_flight_fetch_defers_even_immediate_pruning() {
    let f = Fixture::new().await;
    let manager = &f.manager;
    git(&f.checkout, &["config", "gc.pruneExpire", "now"]);
    let object = f.expire_scratch().await;
    let fetch = manager
        .spaces
        .gates
        .lock_fetch(f.workspace.repository_id())
        .await;
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    assert!(checkpoint_refs(&f.checkout).is_empty());
    assert!(object.exists(), "{object:?}");
    drop(fetch);
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    assert!(!object.exists(), "{object:?}");
}
