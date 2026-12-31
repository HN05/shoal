//! A home and its replica in one process: two daemons whose relay answers
//! each one's sync calls with the other's spaces.
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::placement::Placing;
use shoal_protocol::hub::pool::PooledTask;
use shoal_protocol::hub::{Machine, Member, routing::Vouched};
use shoal_protocol::model::Access;
use shoal_protocol::placement::snapshot::{Mode, Request};
use shoal_protocol::protocol::{Body, Operation, SpaceMethod};
use shoal_protocol::space_names::SpaceName;
use tokio::sync::{Notify, watch};

use crate::daemon::{BelowElsewhere, Machines, Relay};
use crate::scope::Caller;
use crate::stand_in::{CONFIG, Fixture, StandIn, machines, relay};
use crate::time::UnixTime;

const HOME: &str = "desk";
const REPLICA: &str = "laptop";

struct Pair {
    this: &'static str,
    other: &'static str,
}

impl Machines for Pair {
    fn machine_name(&self) -> BoxFuture<'_, String> {
        Box::pin(async { self.this.to_owned() })
    }

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>> {
        Box::pin(async { vec![Member::unlisted(member(self.other))] })
    }

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>> {
        machines::Alone.named_machine(named)
    }

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>> {
        machines::Alone.joined_machines()
    }

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>> {
        machines::Alone.place_start(request, poolable)
    }

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>> {
        machines::Alone.open_modes(request)
    }

    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>> {
        machines::Alone.pool_task(task)
    }

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        let this = Machine {
            id: member(self.this),
            name: self.this.to_owned(),
        };
        Box::pin(async { Ok(Some(this)) })
    }
}

fn member(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

/// The link to the other machine, which may be down, and which may hold
/// each acknowledgment until a test releases it.
struct Link {
    peer: OnceLock<Weak<StandIn>>,
    offline: AtomicBool,
    refused: Notify,
    acks_asked: Notify,
    acks: watch::Sender<bool>,
}

impl Link {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            peer: OnceLock::new(),
            offline: AtomicBool::new(false),
            refused: Notify::new(),
            acks_asked: Notify::new(),
            acks: watch::Sender::new(true),
        })
    }

    /// The other machine, once the message fits a frame as on a real link.
    fn reach(&self, method: &SpaceMethod) -> Result<Arc<StandIn>> {
        shoal_protocol::protocol::frame(method)?;
        if self.offline.load(Ordering::SeqCst) {
            self.refused.notify_one();
            anyhow::bail!("the machine is offline");
        }
        (self.peer.get().and_then(Weak::upgrade)).context("the other machine went")
    }

    async fn answer(&self, method: SpaceMethod) -> Result<Body> {
        let peer = self.reach(&method)?;
        Ok(match method {
            SpaceMethod::WorktreeChanged { worktree } => {
                peer.spaces.home_changed(&worktree);
                Body::Ok
            }
            SpaceMethod::AwaitSynced { worktree, seq } => {
                self.acks_asked.notify_one();
                self.acks.subscribe().wait_for(|released| *released).await?;
                Body::SyncAcked(
                    peer.spaces
                        .acknowledge_synced(&*peer, &worktree, seq)
                        .await?,
                )
            }
            method => anyhow::bail!("the link carries no {method:?}"),
        })
    }

    async fn deliver(&self, method: SpaceMethod, file: PathBuf) -> Result<Body> {
        let peer = self.reach(&method)?;
        match method {
            SpaceMethod::SyncWorktree {
                worktree,
                from,
                round,
            } => {
                let round = (&worktree, &from, round);
                (peer.spaces.answer_sync_round(&*peer, round, &file)).await?;
            }
            SpaceMethod::TakeSyncAnswer { worktree, round } => {
                (peer.spaces.take_sync_answer(&worktree, round, &file)).await?;
            }
            method => anyhow::bail!("the link delivers no file with {method:?}"),
        }
        Ok(Body::Ok)
    }
}

struct Linked(Arc<Link>);

impl Relay for Linked {
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>> {
        relay::Alone.vouch(caller)
    }

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>> {
        match operation {
            Operation::Space(method) => Box::pin(self.0.deliver(method, file.to_owned())),
            operation => relay::Alone.deliver_file(machine, operation, caller, file),
        }
    }

    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>> {
        relay::Alone.fetch_package(id, file)
    }

    fn files_stay_here(&self, elsewhere: &str) -> anyhow::Error {
        relay::Alone.files_stay_here(elsewhere)
    }

    fn never_sent(&self, error: &anyhow::Error) -> bool {
        relay::Alone.never_sent(error)
    }

    fn remove_children_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        below: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>> {
        relay::Alone.remove_children_elsewhere(id, below)
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        match operation {
            Operation::Space(method) => Box::pin(self.0.answer(method)),
            operation => relay::Alone.ask_machine(machine, operation, caller),
        }
    }
}

async fn machine(this: &'static str, other: &'static str, link: &Arc<Link>) -> Fixture {
    let link = link.clone();
    Fixture::supplying(CONFIG, move |supplied| {
        supplied.alone();
        supplied.machines = Box::new(Pair { this, other });
        supplied.relay = Box::new(Linked(link.clone()));
    })
    .await
}

/// A worktree on the desk with a replica on the laptop, which the space
/// `work` there writes, or only reads.
struct Synced {
    home: Fixture,
    replica: Fixture,
    to_home: Arc<Link>,
    to_replica: Arc<Link>,
    worktree: WorktreeId,
    home_path: PathBuf,
    replica_path: PathBuf,
}

const WORK: &str = "work";

async fn synced(access: Access) -> Synced {
    let (to_home, to_replica) = (Link::new(), Link::new());
    let home = machine(HOME, REPLICA, &to_replica).await;
    let replica = machine(REPLICA, HOME, &to_home).await;
    (to_home.peer).set(Arc::downgrade(&home.daemon)).unwrap();
    (to_replica.peer)
        .set(Arc::downgrade(&replica.daemon))
        .unwrap();
    let files = [
        ("kept.txt", "kept\n"),
        ("gone.txt", "gone\n"),
        ("old.txt", "old\n"),
    ];
    let home_path = shoal_core::test_support::repository_with(home.root.path(), "home", &files);
    fs::write(home_path.join("untracked.txt"), "untracked\n").unwrap();
    let worktree = WorktreeId::from(WORK.to_owned());
    let elsewhere = worktree.clone();
    seed(&home, &home_path, move |tx| {
        crate::replicas::records::record_elsewhere(tx, &elsewhere, &member(REPLICA));
    })
    .await;
    let order = home
        .spaces
        .order_for_replica(&worktree, &home_path)
        .await
        .unwrap();
    let all = crate::git::checkpoint::Files::All;
    let snapshot = crate::git::checkpoint::snapshot(&home_path, "replica", all)
        .await
        .unwrap();
    let replica_path = replica.root.path().join("replica");
    copy_dir(&home_path, &replica_path);
    let made = crate::replicas::records::StoredReplica {
        worktree_id: worktree.clone(),
        home: member(HOME),
        head: snapshot.head,
        branch: None,
        files: snapshot.commit,
        synced: Some(order.seq),
        home_gone: None,
    };
    let work = SpaceId::from(WORK.to_owned());
    seed(&replica, &replica_path, move |tx| {
        crate::replicas::records::record_replica(tx, made.clone());
        crate::accesses::records::grant(tx, &work, &made.worktree_id, access, None);
    })
    .await;
    Synced {
        home,
        replica,
        to_home,
        to_replica,
        worktree,
        home_path,
        replica_path,
    }
}

async fn seed(
    machine: &Fixture,
    path: &Path,
    records: impl Fn(&shoal_store::Write<'_>) + Send + 'static,
) {
    let path = path.to_owned();
    (machine.store)
        .write(move |tx| {
            let repository = shoal_protocol::test_support::repository("repo", &path);
            shoal_store::test_support::seeds::repository(tx, &repository)?;
            let workspace = shoal_protocol::test_support::workspace(WORK, "repo", "topic", &path);
            shoal_store::test_support::seeds::workspace(tx, &workspace)?;
            records(tx);
            Ok(())
        })
        .await
        .unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    let copied = std::process::Command::new("cp")
        .arg("-R")
        .arg(from)
        .arg(to)
        .status()
        .unwrap();
    assert!(copied.success());
}

/// Makes the copy at `path` ignore `file`, as only it does.
fn exclude(path: &Path, file: &str) {
    let info = path.join(".git/info");
    fs::create_dir_all(&info).unwrap();
    fs::write(info.join("exclude"), format!("{file}\n")).unwrap();
}

fn read(path: &Path, file: &str) -> Option<String> {
    fs::read_to_string(path.join(file)).ok()
}

impl Synced {
    async fn replica_waits_for_home(&self) -> super::waits::Arrived {
        let home = member(HOME);
        let waited = self
            .replica
            .spaces
            .await_saved(&*self.replica, &self.worktree, &home);
        waited.await.unwrap()
    }

    async fn home_waits_for_replica(&self) -> super::waits::Arrived {
        let replica = member(REPLICA);
        let waited = self
            .home
            .spaces
            .await_saved(&*self.home, &self.worktree, &replica);
        waited.await.unwrap()
    }

    async fn sync_replica(&self) -> super::replica::Round {
        let home = member(HOME);
        let at = (self.replica_path.as_path(), &home);
        self.replica
            .spaces
            .sync_replica(&*self.replica, &self.worktree, at)
            .await
            .unwrap()
    }

    async fn order_home(&self) {
        let ordered = self
            .home
            .spaces
            .order_for_replica(&self.worktree, &self.home_path);
        ordered.await.unwrap();
    }

    fn alerts_of_work(&self) -> Vec<(AlertKind, String)> {
        let state = self.replica.store.state();
        let work = SpaceId::from(WORK.to_owned());
        (shoal_daemon_base::alerts::unread_of(&state, Some(&work)).into_iter())
            .map(|alert| {
                let alert = alert.resent();
                (alert.kind, alert.message)
            })
            .collect()
    }
}

#[tokio::test]
async fn a_save_followed_at_once_by_a_wait_is_at_the_home_when_the_wait_ends() {
    let synced = synced(Access::Write).await;
    fs::write(synced.replica_path.join("kept.txt"), "from the laptop\n").unwrap();

    let arrived = synced.replica_waits_for_home().await;

    assert!(arrived.set_aside.is_empty(), "{arrived:?}");
    assert_eq!(
        read(&synced.home_path, "kept.txt").as_deref(),
        Some("from the laptop\n")
    );
}

#[tokio::test]
async fn a_wait_for_a_replica_ends_with_its_acknowledgment_and_not_before() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("kept.txt"), "first\n").unwrap();
    synced.to_replica.acks.send_replace(false);

    let waiting = synced.home_waits_for_replica();
    tokio::pin!(waiting);
    tokio::select! {
        arrived = &mut waiting => panic!("the wait ended before the replica acknowledged: {arrived:?}"),
        () = synced.to_replica.acks_asked.notified() => {}
    }
    let target = super::records::home(&synced.home.store.state(), &synced.worktree).unwrap();
    // A save after the wait began is no part of it.
    fs::write(synced.home_path.join("old.txt"), "later\n").unwrap();
    synced.to_replica.acks.send_replace(true);
    let arrived = waiting.await;

    assert_eq!(arrived.seq, target.seq, "{arrived:?}");
    assert!(arrived.not_applied.is_empty(), "{arrived:?}");
    assert_eq!(
        read(&synced.replica_path, "kept.txt").as_deref(),
        Some("first\n")
    );
}

#[tokio::test]
async fn a_save_that_loses_to_the_home_s_is_kept_aside_and_reported() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("kept.txt"), "from the desk\n").unwrap();
    fs::write(synced.replica_path.join("kept.txt"), "from the laptop\n").unwrap();

    let arrived = synced.replica_waits_for_home().await;

    assert_eq!(
        arrived.set_aside,
        ["kept.txt".to_owned()].into(),
        "{arrived:?}"
    );
    assert_eq!(
        read(&synced.home_path, "kept.txt").as_deref(),
        Some("from the desk\n")
    );
    assert_eq!(
        read(&synced.replica_path, "kept.txt").as_deref(),
        Some("from the desk\n")
    );
    let reference = format!("refs/shoal/kept/files/{}/1", synced.worktree);
    let kept = shoal_core::test_support::git(
        &synced.replica_path,
        &["show", &format!("{reference}:kept.txt")],
    );
    assert_eq!(kept, "from the laptop\n");
    let alerts = synced.alerts_of_work();
    let told = alerts.iter().any(|(kind, message)| {
        *kind == AlertKind::SavesKeptAside
            && message.contains(&reference)
            && message.contains("kept.txt")
    });
    assert!(told, "{alerts:?}");
}

#[tokio::test]
async fn a_wait_while_the_home_is_offline_ends_once_it_is_back() {
    let synced = synced(Access::Write).await;
    synced.to_home.offline.store(true, Ordering::SeqCst);
    fs::write(synced.replica_path.join("kept.txt"), "while offline\n").unwrap();

    let waiting = synced.replica_waits_for_home();
    tokio::pin!(waiting);
    tokio::select! {
        arrived = &mut waiting => panic!("the wait ended while the home was offline: {arrived:?}"),
        () = synced.to_home.refused.notified() => {}
    }
    assert_eq!(
        read(&synced.home_path, "kept.txt").as_deref(),
        Some("kept\n")
    );
    synced.to_home.offline.store(false, Ordering::SeqCst);
    let arrived = waiting.await;

    assert!(arrived.set_aside.is_empty(), "{arrived:?}");
    assert_eq!(
        read(&synced.home_path, "kept.txt").as_deref(),
        Some("while offline\n")
    );
}

/// Renames, deletions, new directories, modes and symlinks.
fn rebuild(path: &Path) {
    fs::rename(path.join("old.txt"), path.join("renamed.txt")).unwrap();
    fs::remove_file(path.join("gone.txt")).unwrap();
    fs::create_dir_all(path.join("src/nested")).unwrap();
    fs::write(path.join("src/nested/lib.rs"), "fn built() {}\n").unwrap();
    fs::write(path.join("run.sh"), "#!/bin/sh\n").unwrap();
    fs::set_permissions(path.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("renamed.txt", path.join("link")).unwrap();
}

fn assert_rebuilt(path: &Path) {
    assert_eq!(read(path, "old.txt"), None);
    assert_eq!(read(path, "gone.txt"), None);
    assert_eq!(read(path, "renamed.txt").as_deref(), Some("old\n"));
    assert_eq!(
        read(path, "src/nested/lib.rs").as_deref(),
        Some("fn built() {}\n")
    );
    let mode = fs::metadata(path.join("run.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111, "{mode:o}");
    assert_eq!(
        fs::read_link(path.join("link")).unwrap(),
        Path::new("renamed.txt")
    );
    assert_eq!(read(path, "untracked.txt").as_deref(), Some("untracked\n"));
}

#[tokio::test]
async fn a_build_of_many_files_with_renames_and_deletions_reaches_the_home() {
    let synced = synced(Access::Write).await;
    rebuild(&synced.replica_path);

    let arrived = synced.replica_waits_for_home().await;

    assert!(arrived.set_aside.is_empty(), "{arrived:?}");
    assert_rebuilt(&synced.home_path);
}

#[tokio::test]
async fn a_build_at_the_home_reaches_the_replica() {
    let synced = synced(Access::Write).await;
    rebuild(&synced.home_path);

    let arrived = synced.home_waits_for_replica().await;

    assert!(arrived.not_applied.is_empty(), "{arrived:?}");
    assert_rebuilt(&synced.replica_path);
}

#[tokio::test]
async fn ignored_files_stay_on_their_machine() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join(".gitignore"), "*.log\n").unwrap();
    fs::write(synced.home_path.join("build.log"), "home\n").unwrap();

    synced.home_waits_for_replica().await;

    assert_eq!(
        read(&synced.replica_path, ".gitignore").as_deref(),
        Some("*.log\n")
    );
    assert_eq!(read(&synced.replica_path, "build.log"), None);
}

#[tokio::test]
async fn files_whose_names_git_reads_quoted_sync_their_changes_and_deletions() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("Icon\r"), "first\n").unwrap();
    fs::write(synced.home_path.join("\"q\"x"), "first\n").unwrap();
    synced.home_waits_for_replica().await;
    fs::write(synced.home_path.join("Icon\r"), "second\n").unwrap();
    fs::remove_file(synced.home_path.join("\"q\"x")).unwrap();

    let taken = synced.home_waits_for_replica().await;
    fs::write(synced.replica_path.join("Icon\r"), "third\n").unwrap();
    let sent = synced.replica_waits_for_home().await;

    assert!(taken.not_applied.is_empty(), "{taken:?}");
    assert!(sent.set_aside.is_empty(), "{sent:?}");
    assert_eq!(read(&synced.replica_path, "\"q\"x"), None);
    assert_eq!(
        read(&synced.home_path, "Icon\r").as_deref(),
        Some("third\n")
    );
}

#[tokio::test]
async fn a_round_larger_than_a_message_crosses_both_ways() {
    let synced = synced(Access::Write).await;
    let large = "x".repeat(300 * 1024);
    fs::write(synced.replica_path.join("large.txt"), &large).unwrap();

    synced.replica_waits_for_home().await;

    assert_eq!(
        read(&synced.home_path, "large.txt").as_deref(),
        Some(large.as_str())
    );
    let larger = "y".repeat(400 * 1024);
    fs::write(synced.home_path.join("large.txt"), &larger).unwrap();

    synced.home_waits_for_replica().await;

    assert_eq!(
        read(&synced.replica_path, "large.txt").as_deref(),
        Some(larger.as_str())
    );
}

#[tokio::test]
async fn a_file_ignored_after_it_synced_stays_on_both_machines() {
    let synced = synced(Access::Write).await;
    exclude(&synced.replica_path, "untracked.txt");

    let arrived = synced.replica_waits_for_home().await;

    assert!(arrived.set_aside.is_empty(), "{arrived:?}");
    let left = Some("untracked\n");
    assert_eq!(read(&synced.home_path, "untracked.txt").as_deref(), left);
    assert_eq!(read(&synced.replica_path, "untracked.txt").as_deref(), left);
    exclude(&synced.home_path, "untracked.txt");

    synced.home_waits_for_replica().await;

    assert_eq!(read(&synced.home_path, "untracked.txt").as_deref(), left);
    assert_eq!(read(&synced.replica_path, "untracked.txt").as_deref(), left);
}

#[tokio::test]
async fn a_save_to_a_file_the_home_ignores_is_kept_aside_and_leaves_the_home_s() {
    let synced = synced(Access::Write).await;
    exclude(&synced.home_path, ".env");
    fs::write(synced.home_path.join(".env"), "the desk's secret\n").unwrap();
    synced.order_home().await;
    fs::write(synced.replica_path.join(".env"), "the laptop's\n").unwrap();

    let arrived = synced.replica_waits_for_home().await;

    assert_eq!(
        read(&synced.home_path, ".env").as_deref(),
        Some("the desk's secret\n")
    );
    assert_eq!(arrived.set_aside, BTreeSet::from([".env".to_owned()]));
    let alerts = synced.alerts_of_work();
    assert!(
        (alerts.iter())
            .any(|(kind, message)| *kind == AlertKind::SavesKeptAside && message.contains(".env")),
        "{alerts:?}"
    );
}

#[tokio::test]
async fn a_read_only_replica_takes_the_home_s_changes_and_keeps_its_saves_aside() {
    let synced = synced(Access::Read).await;
    fs::write(synced.home_path.join("old.txt"), "from the desk\n").unwrap();
    fs::write(synced.replica_path.join("kept.txt"), "from the laptop\n").unwrap();

    synced.sync_replica().await;

    assert_eq!(
        read(&synced.replica_path, "old.txt").as_deref(),
        Some("from the desk\n")
    );
    assert_eq!(
        read(&synced.replica_path, "kept.txt").as_deref(),
        Some("kept\n")
    );
    assert_eq!(
        read(&synced.home_path, "kept.txt").as_deref(),
        Some("kept\n")
    );
    let alerts = synced.alerts_of_work();
    let told = alerts
        .iter()
        .any(|(kind, message)| *kind == AlertKind::SavesKeptAside && message.contains("read-only"));
    assert!(told, "{alerts:?}");
}

/// Replaces the replica's `old.txt` with a directory holding an ignored
/// file, which blocks any write of `old.txt`.
fn block_old_txt(synced: &Synced) {
    let old = synced.replica_path.join("old.txt");
    fs::remove_file(&old).unwrap();
    fs::create_dir(&old).unwrap();
    fs::write(old.join("build.log"), "output\n").unwrap();
    exclude(&synced.replica_path, "build.log");
}

fn clear_old_txt(synced: &Synced) {
    fs::remove_dir_all(synced.replica_path.join("old.txt")).unwrap();
}

impl Synced {
    fn kept_refs(&self) -> Vec<String> {
        let refs = shoal_core::test_support::git(
            &self.replica_path,
            &["for-each-ref", "refs/shoal/kept/"],
        );
        refs.lines().map(str::to_owned).collect()
    }

    fn kept_alerts(&self) -> usize {
        (self.alerts_of_work().iter())
            .filter(|(kind, _)| *kind == AlertKind::SavesKeptAside)
            .count()
    }
}

#[tokio::test]
async fn a_refused_save_whose_path_stays_blocked_is_kept_and_told_once() {
    let synced = synced(Access::Read).await;
    block_old_txt(&synced);

    synced.sync_replica().await;
    synced.sync_replica().await;

    assert_eq!(synced.kept_refs().len(), 1, "{:?}", synced.kept_refs());
    assert_eq!(synced.kept_alerts(), 1);
    assert_eq!(
        read(&synced.replica_path, "old.txt/build.log").as_deref(),
        Some("output\n")
    );
}

#[tokio::test]
async fn a_refused_save_s_file_takes_the_home_s_content_once_its_path_clears() {
    let synced = synced(Access::Read).await;
    block_old_txt(&synced);
    synced.sync_replica().await;
    clear_old_txt(&synced);

    synced.sync_replica().await;

    assert_eq!(
        read(&synced.replica_path, "old.txt").as_deref(),
        Some("old\n")
    );
    assert_eq!(synced.kept_refs().len(), 1, "{:?}", synced.kept_refs());
    assert_eq!(synced.kept_alerts(), 1);
}

#[tokio::test]
async fn a_save_that_lost_to_the_home_while_its_path_stays_blocked_is_kept_and_told_once() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("old.txt"), "from the desk\n").unwrap();
    synced.order_home().await;
    block_old_txt(&synced);

    synced.sync_replica().await;
    synced.sync_replica().await;

    assert_eq!(synced.kept_refs().len(), 1, "{:?}", synced.kept_refs());
    assert_eq!(synced.kept_alerts(), 1);
    assert_eq!(
        read(&synced.home_path, "old.txt").as_deref(),
        Some("from the desk\n")
    );
}

#[tokio::test]
async fn a_wait_reports_a_save_kept_aside_in_an_earlier_round_while_its_path_stays_blocked() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("old.txt"), "from the desk\n").unwrap();
    synced.order_home().await;
    block_old_txt(&synced);
    synced.sync_replica().await;

    let arrived = synced.replica_waits_for_home().await;

    assert_eq!(
        arrived.set_aside,
        ["old.txt".to_owned()].into(),
        "{arrived:?}"
    );
    assert_eq!(synced.kept_alerts(), 1);
}

#[tokio::test]
async fn a_lost_save_s_file_takes_the_home_s_content_once_its_path_clears() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("old.txt"), "from the desk\n").unwrap();
    synced.order_home().await;
    block_old_txt(&synced);
    synced.sync_replica().await;
    clear_old_txt(&synced);

    synced.sync_replica().await;

    assert_eq!(
        read(&synced.replica_path, "old.txt").as_deref(),
        Some("from the desk\n")
    );
    assert_eq!(synced.kept_refs().len(), 1, "{:?}", synced.kept_refs());
    assert_eq!(synced.kept_alerts(), 1);
}

#[tokio::test]
async fn a_save_based_on_a_version_the_home_replaced_since_loses() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("kept.txt"), "from the desk\n").unwrap();
    synced.sync_replica().await;
    fs::write(synced.home_path.join("kept.txt"), "again\n").unwrap();
    synced.order_home().await;
    fs::write(synced.replica_path.join("kept.txt"), "from the laptop\n").unwrap();

    let round = synced.sync_replica().await;

    assert_eq!(round.set_aside, ["kept.txt".to_owned()], "{round:?}");
    assert_eq!(
        read(&synced.replica_path, "kept.txt").as_deref(),
        Some("again\n")
    );
}

#[tokio::test]
async fn a_replica_s_round_resent_after_a_lost_answer_keeps_nothing_aside() {
    let synced = synced(Access::Write).await;
    fs::write(synced.replica_path.join("kept.txt"), "from the laptop\n").unwrap();
    let sync = super::records::replica(&synced.replica.store.state(), &synced.worktree);
    assert!(sync.is_none(), "{sync:?}");
    synced.sync_replica().await;
    fs::write(synced.home_path.join("kept.txt"), "from the desk\n").unwrap();
    synced.order_home().await;
    // As if the answer never arrived: the replica sends the same change
    // based on the same version again.
    let made = crate::replicas::records::replica(&synced.replica.store.state(), &synced.worktree);
    let made = made.unwrap();
    let tree = crate::git::synced_files::tree_of(&synced.replica_path, &made.files)
        .await
        .unwrap();
    let before =
        super::records::StoredReplicaSync::made_from(&synced.worktree, made.synced.unwrap(), tree);
    synced
        .replica
        .spaces
        .record_replica_sync(&synced.replica_path, before)
        .await
        .unwrap();

    let round = synced.sync_replica().await;

    assert!(round.set_aside.is_empty(), "{round:?}");
    assert_eq!(
        read(&synced.replica_path, "kept.txt").as_deref(),
        Some("from the desk\n")
    );
}

fn held_objects(path: &Path, reference: &str) -> String {
    shoal_core::test_support::git(path, &["rev-list", "--objects", reference])
}

#[tokio::test]
async fn each_recorded_tree_stays_held_while_its_record_lasts() {
    let synced = synced(Access::Write).await;
    fs::write(synced.replica_path.join("kept.txt"), "from the laptop\n").unwrap();
    synced.sync_replica().await;
    let gone = WorktreeId::from("0ld0ne".to_owned());
    let tree = crate::git::synced_files::scan(&synced.replica_path)
        .await
        .unwrap()
        .tree;
    let left = (&gone, super::holding::Record::Replica);
    super::holding::hold(&synced.replica_path, left, &tree, None)
        .await
        .unwrap();

    let dropped = (synced.replica.spaces)
        .expire_sync_refs(&synced.replica_path, UnixTime::EPOCH)
        .await
        .unwrap();

    assert!(dropped);
    let home = super::records::home(&synced.home.store.state(), &synced.worktree).unwrap();
    let replica = super::records::replica(&synced.replica.store.state(), &synced.worktree).unwrap();
    let held = |path: &Path, record| {
        held_objects(path, &super::holding::recorded(&synced.worktree, record))
    };
    let held_home = held(&synced.home_path, super::holding::Record::Home);
    assert!(held_home.contains(&home.tree), "{held_home}");
    let held_replica = held(&synced.replica_path, super::holding::Record::Replica);
    assert!(held_replica.contains(&replica.tree), "{held_replica}");
    let refs =
        shoal_core::test_support::git(&synced.replica_path, &["for-each-ref", "refs/shoal/sync/"]);
    assert!(!refs.contains(gone.as_str()), "{refs}");
}

#[tokio::test]
async fn saves_kept_aside_stay_for_the_restore_retention() {
    let synced = synced(Access::Write).await;
    fs::write(synced.home_path.join("kept.txt"), "from the desk\n").unwrap();
    fs::write(synced.replica_path.join("kept.txt"), "from the laptop\n").unwrap();
    synced.replica_waits_for_home().await;
    let reference = format!("refs/shoal/kept/files/{}/1", synced.worktree);
    let expire = |before| (synced.replica.spaces).expire_sync_refs(&synced.replica_path, before);
    let kept_refs = || {
        shoal_core::test_support::git(&synced.replica_path, &["for-each-ref", "refs/shoal/kept/"])
    };

    expire(UnixTime::now() - std::time::Duration::from_secs(3600))
        .await
        .unwrap();
    let still = kept_refs();
    let past = expire(UnixTime::now() + std::time::Duration::from_secs(60))
        .await
        .unwrap();

    assert!(still.contains(&reference), "{still}");
    assert!(past && kept_refs().is_empty(), "{}", kept_refs());
}

#[tokio::test]
async fn a_replica_made_before_sync_keeps_its_saves_aside_and_takes_every_home_file() {
    let synced = synced(Access::Write).await;
    let worktree = synced.worktree.clone();
    let made = crate::replicas::records::replica(&synced.replica.store.state(), &worktree);
    let made = crate::replicas::records::StoredReplica {
        synced: None,
        ..made.unwrap()
    };
    (synced.replica.store)
        .write(move |tx| {
            crate::replicas::records::record_replica(tx, made);
            Ok(())
        })
        .await
        .unwrap();
    // The home changed before its copies started syncing.
    fs::write(synced.home_path.join("old.txt"), "changed at the home\n").unwrap();
    fs::remove_file(synced.home_path.join("gone.txt")).unwrap();
    fs::write(synced.home_path.join("added.txt"), "added at the home\n").unwrap();
    let forgotten = worktree.clone();
    (synced.home.store)
        .write(move |tx| {
            super::records::forget_home(tx, &forgotten);
            Ok(())
        })
        .await
        .unwrap();
    synced.order_home().await;
    fs::write(synced.replica_path.join("old.txt"), "saved on the laptop\n").unwrap();

    let round = synced.sync_replica().await;

    assert!(round.set_aside.is_empty(), "{round:?}");
    let home_files = ["old.txt", "gone.txt", "added.txt", "kept.txt"];
    for file in home_files {
        assert_eq!(
            read(&synced.replica_path, file),
            read(&synced.home_path, file),
            "{file}"
        );
    }
    assert_eq!(
        read(&synced.home_path, "old.txt").as_deref(),
        Some("changed at the home\n")
    );
    let reference = format!("refs/shoal/kept/files/{worktree}/1");
    let kept = shoal_core::test_support::git(
        &synced.replica_path,
        &["show", &format!("{reference}:old.txt")],
    );
    assert_eq!(kept, "saved on the laptop\n");
    let told = synced.alerts_of_work().into_iter().any(|(kind, message)| {
        kind == AlertKind::SavesKeptAside && message.contains("before Shoal synced replicas")
    });
    assert!(told, "{:?}", synced.alerts_of_work());
    // Its next round syncs as any replica's does.
    fs::write(synced.replica_path.join("kept.txt"), "later\n").unwrap();
    synced.sync_replica().await;
    assert_eq!(
        read(&synced.home_path, "kept.txt").as_deref(),
        Some("later\n")
    );
}
