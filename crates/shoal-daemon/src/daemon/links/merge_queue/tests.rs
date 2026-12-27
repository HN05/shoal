use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use shoal_forge_types::{
    items::{
        item::{Item, ItemState},
        link::ItemKind,
    },
    updates::{Update, UpdateKind},
};
use shoal_ids::{member_ids::MemberId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_links::merge_queue::rank;
use shoal_protocol::{
    alerts::AlertKind,
    hub::polls::{MachinePolls, PollNews},
    reviews::ReviewTarget,
    space_names::SpaceSelector,
    status_lines::QueuePlace,
    time::UnixTime,
};
use shoal_refs::CommitId;
use shoal_reviews::store as review_store;
use shoal_store::transitions::Transition;

use super::forge::{self, AGENT, FailedRun, Pull, QueueRun, Shared, USER, label_event, push_event};
use crate::{
    daemon::{
        Manager,
        links::wait::test_support::register_watch,
        test_support::{configure, git, git_with_identity, manager},
    },
    model::Space,
};

const CHECK: &str = "ci / test";
const CONFIG: &str =
    "[merge]\nmethod = \"rebase\"\n[merge.queue]\nenabled = true\nchecks = [\"ci / test\"]\n";

/// A registered checkout of `team/repo`, whose forge holds `main` and PRs
/// from the branches `one` and `two`, each adding its own file.
struct Queue {
    _root: tempfile::TempDir,
    _server: shoal_forge::test_support::Server,
    manager: Arc<Manager>,
    remote: PathBuf,
    state: Shared,
    repository: RepositoryId,
}

impl Queue {
    async fn new() -> Self {
        let (root, manager) = manager().await;
        let remote = root.path().join("forge/remote.git");
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "--quiet", "-b", "main"]);
        std::fs::write(work.join(".shoal.toml"), CONFIG).unwrap();
        git(&work, &["add", ".shoal.toml"]);
        git_with_identity(&work, &["commit", "--quiet", "-m", "Turn the queue on"]);
        git(
            root.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                "-b",
                "main",
                remote.to_str().unwrap(),
            ],
        );
        let remote_url = remote.to_str().unwrap();
        git(&work, &["push", "--quiet", remote_url, "main"]);
        let state = Shared::default();
        let server = forge::start(remote.clone(), state.clone());
        let repository = register(&manager, root.path(), &remote, &server.host).await;
        let queue = Self {
            _root: root,
            _server: server,
            manager,
            remote,
            state,
            repository,
        };
        queue.open_pull(1, "one", &work);
        queue.open_pull(2, "two", &work);
        queue
    }

    /// Opens PR `number` from a new branch with one commit adding the file
    /// `branch`, not yet labelled.
    fn open_pull(&self, number: u64, branch: &str, work: &Path) {
        git(work, &["switch", "--quiet", "-c", branch, "main"]);
        std::fs::write(work.join(branch), format!("{branch}\n")).unwrap();
        git(work, &["add", branch]);
        git_with_identity(work, &["commit", "--quiet", "-m", branch]);
        let head = git(work, &["rev-parse", "HEAD"]).trim().to_owned();
        git(
            work,
            &["push", "--quiet", self.remote.to_str().unwrap(), branch],
        );
        let pull_ref = format!("refs/pull/{number}/head");
        git(&self.remote, &["update-ref", &pull_ref, &head]);
        git(work, &["switch", "--quiet", "main"]);
        let pull = Pull {
            title: format!("Add {branch}"),
            branch: branch.to_owned(),
            base: "main".to_owned(),
            head: head.clone(),
            state: "open",
            merge_commit: None,
            labels: Vec::new(),
            events: vec![push_event(&head)],
        };
        self.state.lock().unwrap().pulls.insert(number, pull);
    }

    fn label(&self, number: u64, login: &str) {
        let mut state = self.state.lock().unwrap();
        let pull = state.pulls.get_mut(&number).unwrap();
        pull.labels.push("merge".into());
        pull.events.push(label_event("merge", true, login));
    }

    async fn drive(&self) {
        self.drive_at(Instant::now()).await;
    }

    async fn drive_at(&self, now: Instant) {
        (self.manager.links)
            .drive_merge_queues(&*self.manager, now)
            .await;
    }

    fn remote_ref(&self, reference: &str) -> Option<String> {
        let output = std::process::Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", reference])
            .current_dir(&self.remote)
            .output()
            .unwrap();
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).unwrap().trim().to_owned())
    }

    fn queue_tip(&self) -> String {
        (self.remote_ref("refs/heads/shoal/queue/main")).expect("the queue holds a batch")
    }

    /// Fails the check on `commit` in Actions run `run`, whose job failed
    /// at `step` with `log`.
    fn fail(&self, commit: &str, run: u64, step: &str, log: &str) {
        let target = format!("/team/repo/actions/runs/{run}/jobs/0");
        let status = (CHECK.to_owned(), "failure".to_owned(), target);
        let mut state = self.state.lock().unwrap();
        state.statuses.insert(commit.to_owned(), vec![status]);
        let run_state = FailedRun {
            commit: commit.to_owned(),
            step: step.to_owned(),
            log: log.to_owned(),
        };
        state.runs.insert(run, run_state);
    }

    fn pass(&self, commit: &str, state: &str) {
        let status = (
            CHECK.to_owned(),
            state.to_owned(),
            format!("http://ci/{commit}"),
        );
        self.state
            .lock()
            .unwrap()
            .statuses
            .insert(commit.to_owned(), vec![status]);
    }

    /// Where PR `number`'s status line places it in the queue.
    async fn place(&self, number: u64) -> Option<QueuePlace> {
        let pull = self.pull(number);
        let host = &self._server.host;
        let item = Item {
            kind: ItemKind::Pr,
            number,
            url: format!("http://{host}/team/repo/pulls/{number}")
                .parse()
                .unwrap(),
            title: pull.title,
            state: ItemState::Open,
            labels: pull.labels,
            assignees: Vec::new(),
            milestone: None,
            pr: None,
        };
        (self.manager.links)
            .pull_queue_place(&*self.manager, &self.repository, &item)
            .await
            .unwrap()
    }

    fn pull(&self, number: u64) -> Pull {
        self.state.lock().unwrap().pulls[&number].clone()
    }
}

/// Gives `manager` the user's and the agent's logins for the forge at
/// `host`, and registers a checkout of its `team/repo` under `root`.
async fn register(manager: &Manager, root: &Path, remote: &Path, host: &str) -> RepositoryId {
    configure(
        manager,
        &format!(
            "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n\
             agent_token = \"agent\"\n"
        ),
    )
    .await;
    let checkout = root.join("repo");
    // Only the default branch, as a checkout made before the PRs were, so
    // that a workspace there can take a PR's branch name.
    let remote = remote.to_str().unwrap();
    git(
        root,
        &["clone", "--quiet", "--single-branch", remote, "repo"],
    );
    let origin = format!("http://{host}/team/repo");
    git(&checkout, &["remote", "set-url", "origin", &origin]);
    (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap()
        .id
}

#[tokio::test]
async fn two_labelled_prs_land_in_one_batch() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.label(2, USER);
    assert_eq!(queue.place(1).await, Some(QueuePlace::Queued));

    queue.drive().await;
    let tip = queue.queue_tip();
    let files = git(&queue.remote, &["ls-tree", "--name-only", &tip]);
    assert!(files.contains("one") && files.contains("two"), "{files}");
    assert_eq!(queue.place(1).await, Some(QueuePlace::InBatch));
    assert_eq!(queue.place(2).await, Some(QueuePlace::InBatch));
    queue.pass(&tip, "success");
    queue.drive().await;

    assert_eq!(queue.place(1).await, None);

    assert_eq!(
        queue.remote_ref("refs/heads/main").as_deref(),
        Some(tip.as_str())
    );
    for number in [1, 2] {
        let pull = queue.pull(number);
        assert!(pull.merge_commit.is_some(), "{pull:?}");
        assert!(pull.labels.is_empty(), "{pull:?}");
        let branch = format!("refs/heads/{}", pull.branch);
        assert_eq!(queue.remote_ref(&branch), None);
    }
    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
    assert_eq!(queue.remote_ref("refs/shoal/queue/main"), None);
}

#[tokio::test]
async fn a_label_the_agent_added_queues_nothing() {
    let queue = Queue::new().await;
    queue.label(1, AGENT);

    queue.drive().await;

    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
    let labels = queue.pull(1).labels;
    assert!(labels.contains(&"merge".to_owned()), "{labels:?}");
}

impl Queue {
    fn files_at(&self, commit: &str) -> String {
        git(&self.remote, &["ls-tree", "--name-only", commit])
    }

    fn comments_on(&self, number: u64) -> Vec<String> {
        let state = self.state.lock().unwrap();
        (state.comments.iter())
            .filter(|(on, _)| *on == number)
            .map(|(_, text)| text.clone())
            .collect()
    }

    /// Commits `file` onto `reference` in the forge's repository through a
    /// clone, and returns the new commit.
    fn push_commit(&self, reference: &str, file: &str) -> String {
        let clone = self.remote.parent().unwrap().join(format!("clone-{file}"));
        let remote = self.remote.to_str().unwrap();
        git(
            self.remote.parent().unwrap(),
            &["clone", "--quiet", remote, clone.to_str().unwrap()],
        );
        git(
            &clone,
            &[
                "fetch",
                "--quiet",
                "origin",
                &format!("{reference}:refs/pushed"),
            ],
        );
        git(&clone, &["switch", "--quiet", "--detach", "refs/pushed"]);
        std::fs::write(clone.join(file), format!("{file}\n")).unwrap();
        git(&clone, &["add", file]);
        git_with_identity(&clone, &["commit", "--quiet", "-m", file]);
        git(
            &clone,
            &["push", "--quiet", "origin", &format!("HEAD:{reference}")],
        );
        git(&clone, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn push_to_pull(&self, number: u64, file: &str) {
        let branch = format!("refs/heads/{}", self.pull(number).branch);
        let head = self.push_commit(&branch, file);
        git(
            &self.remote,
            &["update-ref", &format!("refs/pull/{number}/head"), &head],
        );
        let mut state = self.state.lock().unwrap();
        let pull = state.pulls.get_mut(&number).unwrap();
        pull.head = head.clone();
        pull.events.push(push_event(&head));
    }

    fn unlabel_by_user(&self, number: u64) {
        let mut state = self.state.lock().unwrap();
        let pull = state.pulls.get_mut(&number).unwrap();
        pull.labels.retain(|label| label != "merge");
        pull.events.push(label_event("merge", false, USER));
    }
}

#[tokio::test]
async fn a_failed_batch_lands_its_front_half_and_removes_the_pr_at_fault() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.label(2, USER);
    queue.drive().await;
    let failed = queue.queue_tip();
    queue.pass(&failed, "failure");

    queue.drive().await;
    let front = queue.queue_tip();
    assert!(
        !queue.files_at(&front).contains("two"),
        "{}",
        queue.files_at(&front)
    );
    queue.pass(&front, "success");
    // PR 2 replayed onto the landed front is the failed batch's commit again.
    queue.drive().await;

    assert_eq!(
        queue.remote_ref("refs/heads/main").as_deref(),
        Some(front.as_str())
    );
    assert!(queue.pull(1).merge_commit.is_some());
    let pull = queue.pull(2);
    assert!(
        pull.merge_commit.is_none() && pull.labels.is_empty(),
        "{pull:?}"
    );
    let comments = queue.comments_on(2);
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(
        comments[0].contains(&format!("http://ci/{failed}")),
        "{comments:?}"
    );
    assert!(queue.comments_on(1).is_empty());
    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
}

#[tokio::test]
async fn a_push_to_a_queued_pr_replaces_the_batch_without_it() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.label(2, USER);
    queue.drive().await;

    queue.push_to_pull(2, "later");
    queue.drive().await;

    let tip = queue.queue_tip();
    assert!(
        !queue.files_at(&tip).contains("two"),
        "{}",
        queue.files_at(&tip)
    );
    assert!(queue.pull(2).labels.is_empty());
    assert_eq!(queue.comments_on(2).len(), 1);
}

#[tokio::test]
async fn a_removed_label_replaces_the_batch_without_its_pr() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.label(2, USER);
    queue.drive().await;

    queue.unlabel_by_user(2);
    queue.drive().await;

    let tip = queue.queue_tip();
    assert!(
        !queue.files_at(&tip).contains("two"),
        "{}",
        queue.files_at(&tip)
    );
    assert!(queue.comments_on(2).is_empty());
}

#[tokio::test]
async fn a_default_branch_moved_from_outside_replaces_the_batch() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.label(2, USER);
    queue.drive().await;
    let stale = queue.queue_tip();

    let moved = queue.push_commit("refs/heads/main", "outside");
    queue.drive().await;

    let tip = queue.queue_tip();
    assert_ne!(tip, stale);
    let files = queue.files_at(&tip);
    assert!(
        ["one", "two", "outside"]
            .iter()
            .all(|file| files.contains(file)),
        "{files}"
    );
    git(
        &queue.remote,
        &["merge-base", "--is-ancestor", &moved, &tip],
    );
}

async fn stopped_alerts(manager: &Manager) -> usize {
    let alerts = manager.notifications.list(false, 20).await.unwrap();
    (alerts.iter())
        .filter(|alert| alert.kind == AlertKind::MergeQueueStopped)
        .count()
}

impl Queue {
    fn set_refuses_marks(&self, refuses: bool) {
        self.state.lock().unwrap().refuses_marks = refuses;
    }
}

#[tokio::test]
async fn a_refused_mark_keeps_the_landing_until_the_forge_marks_the_pr() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.drive().await;
    let tip = queue.queue_tip();
    queue.pass(&tip, "success");
    queue.set_refuses_marks(true);

    queue.drive().await;
    queue.drive().await;

    assert_eq!(
        queue.remote_ref("refs/heads/main").as_deref(),
        Some(tip.as_str())
    );
    let pull = queue.pull(1);
    assert_eq!((pull.state, pull.merge_commit.as_deref()), ("open", None));
    let record = queue.remote_ref("refs/shoal/queue/main");
    assert!(record.is_some(), "the landing record went");
    assert_eq!(stopped_alerts(&queue.manager).await, 1);

    queue.set_refuses_marks(false);
    queue.drive().await;

    let pull = queue.pull(1);
    assert_eq!(pull.merge_commit.as_deref(), Some(tip.as_str()));
    assert!(pull.labels.is_empty(), "{pull:?}");
    assert_eq!(queue.remote_ref("refs/shoal/queue/main"), None);
}

impl Queue {
    fn set_unreadable(&self, number: u64, unreadable: bool) {
        let failing = &mut self.state.lock().unwrap().failing_pulls;
        match unreadable {
            true => failing.insert(number),
            false => failing.remove(&number),
        };
    }
}

#[tokio::test]
async fn an_unreadable_pr_beside_a_landable_one_lets_it_land_and_alerts_once() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.label(2, USER);
    queue.set_unreadable(1, true);
    let start = Instant::now();

    queue.drive_at(start).await;
    let tip = queue.queue_tip();
    let files = queue.files_at(&tip);
    assert!(files.contains("two") && !files.contains("one"), "{files}");
    queue.pass(&tip, "success");
    queue.drive_at(start + rank::GRACE).await;

    assert!(queue.pull(2).merge_commit.is_some(), "{:?}", queue.pull(2));
    let unread = queue.pull(1);
    assert_eq!((unread.state, unread.merge_commit), ("open", None));
    assert_eq!(unread.labels, ["merge"]);
    assert_eq!(stopped_alerts(&queue.manager).await, 1);
    queue.drive_at(start + rank::GRACE * 2).await;
    assert_eq!(stopped_alerts(&queue.manager).await, 1);
}

#[tokio::test]
async fn a_machine_that_hears_of_no_other_driver_tells_of_an_unreadable_pr_while_it_waits() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.set_unreadable(1, true);
    queue.unheard_network().await;
    let start = Instant::now();

    for round in 0..4 {
        queue.drive_at(start + rank::GRACE * round).await;
    }

    assert_eq!(stopped_alerts(&queue.manager).await, 1);
}

#[tokio::test]
async fn a_landed_pr_that_does_not_read_keeps_the_record_until_it_reads() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.label(2, USER);
    queue.drive().await;
    let tip = queue.queue_tip();
    queue.pass(&tip, "success");
    queue.set_refuses_marks(true);
    queue.drive().await;
    assert_eq!(queue.remote_ref("refs/heads/main"), Some(tip.clone()));

    queue.set_refuses_marks(false);
    queue.set_unreadable(1, true);
    queue.drive().await;

    assert!(queue.pull(2).merge_commit.is_some(), "{:?}", queue.pull(2));
    assert_eq!(queue.pull(1).merge_commit, None);
    assert!(queue.remote_ref("refs/shoal/queue/main").is_some());

    queue.set_unreadable(1, false);
    queue.drive().await;

    assert!(queue.pull(1).merge_commit.is_some(), "{:?}", queue.pull(1));
    assert_eq!(queue.remote_ref("refs/shoal/queue/main"), None);
}

#[tokio::test]
async fn a_landed_branch_that_an_open_pr_builds_on_stays() {
    let queue = Queue::new().await;
    queue.state.lock().unwrap().pulls.get_mut(&2).unwrap().base = "one".to_owned();
    queue.label(1, USER);
    queue.drive().await;
    queue.pass(&queue.queue_tip(), "success");

    queue.drive().await;

    assert!(queue.pull(1).merge_commit.is_some());
    assert!(queue.remote_ref("refs/heads/one").is_some());
    assert_eq!(queue.pull(2).state, "open");
}

#[tokio::test]
async fn a_pr_closed_outside_the_queue_loses_its_label() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.state.lock().unwrap().pulls.get_mut(&1).unwrap().state = "closed";

    queue.drive().await;

    assert!(queue.pull(1).labels.is_empty());
    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
}

#[tokio::test]
async fn a_pr_no_review_covers_waits_while_merges_need_one() {
    let queue = Queue::new().await;
    let host = queue._server.host.clone();
    configure(
        &queue.manager,
        &format!(
            "[review]\nrequire_for_merge = 'all'\n[machine.forges.\"{host}\"]\n\
             type = \"forgejo\"\nuser_token = \"user\"\nagent_token = \"agent\"\n"
        ),
    )
    .await;
    queue.label(1, USER);

    queue.drive().await;

    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
    let labels = queue.pull(1).labels;
    assert!(labels.contains(&"merge".to_owned()), "{labels:?}");
}

/// A machine of the queue's network, with its own checkout of the
/// repository.
struct Machine {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    id: MemberId,
    repository: RepositoryId,
}

const HUB_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn own_id() -> MemberId {
    MemberId::from("own".to_owned())
}

impl Queue {
    /// Joins this machine to a network with another one that may drive the
    /// queue too, and has each announce the queue and hear the other.
    async fn network(&self) -> Machine {
        let other = self.unheard_network().await;
        self.exchange(&other);
        other
    }

    /// Another machine that registers the repository, in no network.
    async fn machine(&self) -> Machine {
        let (root, manager) = manager().await;
        let repository = register(&manager, root.path(), &self.remote, &self._server.host).await;
        Machine {
            _root: root,
            manager,
            id: MemberId::from("other".to_owned()),
            repository,
        }
    }

    /// Joins this machine and another to a network whose hub has told
    /// neither of the other yet, and has each drive a round.
    async fn unheard_network(&self) -> Machine {
        let other = self.machine().await;
        let own = own_id();
        for (manager, id) in [(&self.manager, &own), (&other.manager, &other.id)] {
            let member = id.as_str().to_owned();
            (manager.store)
                .write(move |tx| {
                    let hub = ("https://hub.example.com", HUB_KEY);
                    shoal_hub::test_support::save_membership(tx, &member, &member, hub)
                })
                .await
                .unwrap();
            manager.links.shared_polls().join(id.clone());
            (manager.links)
                .drive_merge_queues(&**manager, Instant::now())
                .await;
        }
        other
    }

    /// Stands in for the hub: each machine hears what both announce now.
    fn exchange(&self, other: &Machine) {
        let own = own_id();
        let machines = [(&self.manager, &own), (&other.manager, &other.id)];
        let roster: Vec<MachinePolls> = (machines.iter())
            .map(|(manager, id)| MachinePolls {
                machine: (*id).clone(),
                report: manager
                    .links
                    .shared_polls()
                    .announcements()
                    .borrow()
                    .clone(),
            })
            .collect();
        for (manager, _) in machines {
            let news = PollNews::Roster(roster.clone());
            manager.links.shared_polls().take(news, UnixTime::now());
        }
    }

    /// The two machines' managers and repositories, the first in rank
    /// first.
    fn ranked<'a>(&'a self, other: &'a Machine) -> [(&'a Arc<Manager>, &'a RepositoryId); 2] {
        let key = format!("{}/team/repo", self._server.host);
        let drivers = [own_id(), other.id.clone()];
        let own = (&self.manager, &self.repository);
        let theirs = (&other.manager, &other.repository);
        match rank::ranking(&key, &drivers)[0] == &own_id() {
            true => [own, theirs],
            false => [theirs, own],
        }
    }

    /// Turns on `[review] require_for_merge` on `manager`.
    async fn require_reviews(&self, manager: &Manager) {
        self.require_reviews_reading_as(manager, "agent").await;
    }

    /// Turns on `[review] require_for_merge` on `manager`, whose agent
    /// account reads with `agent_token`.
    async fn require_reviews_reading_as(&self, manager: &Manager, agent_token: &str) {
        let host = &self._server.host;
        configure(
            manager,
            &format!(
                "[review]\nrequire_for_merge = 'all'\n[machine.forges.\"{host}\"]\n\
                 type = \"forgejo\"\nuser_token = \"user\"\nagent_token = \"{agent_token}\"\n"
            ),
        )
        .await;
    }
}

async fn drive_at(manager: &Arc<Manager>, now: Instant) {
    manager.links.drive_merge_queues(&**manager, now).await;
}

#[tokio::test]
async fn the_next_machine_in_rank_lands_a_batch_after_the_grace_period() {
    let queue = Queue::new().await;
    let other = queue.network().await;
    let [(first, _), (second, _)] = queue.ranked(&other);
    queue.label(1, USER);
    let start = Instant::now();

    drive_at(second, start).await;
    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
    drive_at(first, start).await;
    let tip = queue.queue_tip();
    queue.pass(&tip, "success");
    drive_at(second, start).await;
    assert_ne!(queue.remote_ref("refs/heads/main"), Some(tip.clone()));
    drive_at(second, start + rank::GRACE).await;

    assert_eq!(queue.remote_ref("refs/heads/main"), Some(tip));
    let pull = queue.pull(1);
    assert!(
        pull.merge_commit.is_some() && pull.labels.is_empty(),
        "{pull:?}"
    );
}

/// Records a review of `workspace` at `head`, finished with nothing found
/// unless `running`. A review whose reviewer is `workspace` itself reviews
/// `target` as a top-level reviewer does.
async fn review(
    manager: &Manager,
    workspace: &SpaceId,
    target: ReviewTarget,
    reviewer: &SpaceId,
    head: &str,
    running: bool,
) {
    let (id, reviewer, head) = (workspace.clone(), reviewer.clone(), CommitId::from(head));
    let write = move |tx: &shoal_store::Write<'_>| {
        let at = UnixTime::from_seconds;
        let base = "base".into();
        let commits = review_store::Commits {
            head: &head,
            base: &base,
        };
        let agent = "fake".into();
        let review = review_store::request(tx, &id, &target, (&reviewer, &agent), commits, at(1))?;
        if !running {
            let records = crate::daemon::review_service::ReviewRecords;
            let submitted = review_store::Submitted {
                commits: None,
                summary: Some("Fine."),
                approve: true,
            };
            let submitted = review_store::submit(tx, &records, review, &id, &submitted, at(3))?;
            assert_eq!(submitted, Transition::Moved);
        }
        Ok(())
    };
    manager.store.write(write).await.unwrap();
}

impl Queue {
    /// A workspace on `manager` whose branch PR `number` merges.
    async fn owner(
        &self,
        (manager, repository): (&Arc<Manager>, &RepositoryId),
        number: u64,
    ) -> SpaceId {
        let branch = self.pull(number).branch;
        let workspace =
            manager.create_workspace(repository, branch.as_str().into(), None, None, None);
        workspace.await.unwrap().id
    }

    fn pull_target(&self, number: u64) -> ReviewTarget {
        let pull = self.pull(number);
        let host = &self._server.host;
        ReviewTarget::Pr {
            url: format!("http://{host}/team/repo/pulls/{number}")
                .parse()
                .unwrap(),
            head: pull.branch.as_str().into(),
            base: pull.base.as_str().into(),
            publish: false,
        }
    }
}

#[tokio::test]
async fn a_pr_its_later_machine_reviewed_joins_the_first_batch() {
    let queue = Queue::new().await;
    let other = queue.network().await;
    let [first, second] = queue.ranked(&other);
    queue.require_reviews(first.0).await;
    queue.require_reviews(second.0).await;
    let owner = queue.owner(second, 1).await;
    review(
        second.0,
        &owner,
        ReviewTarget::Workspace,
        &SpaceId::from("reviewer"),
        &queue.pull(1).head,
        false,
    )
    .await;
    queue.label(1, USER);
    let start = Instant::now();

    drive_at(first.0, start).await;
    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
    drive_at(second.0, start).await;
    queue.exchange(&other);
    drive_at(first.0, start).await;

    let files = queue.files_at(&queue.queue_tip());
    assert!(files.contains("one"), "{files}");
}

#[tokio::test]
async fn an_owners_unfinished_review_keeps_a_pr_out_though_a_reviewer_cleared_it() {
    let queue = Queue::new().await;
    let other = queue.network().await;
    let [first, second] = queue.ranked(&other);
    queue.require_reviews(first.0).await;
    queue.require_reviews(second.0).await;
    let head = queue.pull(1).head;
    let owner = queue.owner(second, 1).await;
    review(
        second.0,
        &owner,
        ReviewTarget::Workspace,
        &SpaceId::from("reviewer"),
        &head,
        true,
    )
    .await;
    let reviewer = queue.owner(first, 2).await;
    review(
        first.0,
        &reviewer,
        queue.pull_target(1),
        &reviewer,
        &head,
        false,
    )
    .await;
    queue.label(1, USER);
    let start = Instant::now();

    drive_at(second.0, start).await;
    queue.exchange(&other);
    drive_at(first.0, start).await;

    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
}

#[tokio::test]
async fn a_machine_of_a_network_takes_no_step_before_it_hears_the_others() {
    let queue = Queue::new().await;
    queue.label(1, USER);

    let other = queue.unheard_network().await;
    drive_at(&queue.manager, Instant::now()).await;
    drive_at(&other.manager, Instant::now()).await;
    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);

    queue.exchange(&other);
    let [(first, _), _] = queue.ranked(&other);
    drive_at(first, Instant::now()).await;
    assert!(queue.remote_ref("refs/heads/shoal/queue/main").is_some());
}

#[tokio::test]
async fn an_owners_machine_whose_read_failed_keeps_a_reviewers_clearance_from_counting() {
    let queue = Queue::new().await;
    let other = queue.network().await;
    let [first, second] = queue.ranked(&other);
    queue.require_reviews(first.0).await;
    queue.require_reviews_reading_as(second.0, "broken").await;
    queue.state.lock().unwrap().failing_token = Some("broken");
    // Read, the owner's verdict would clear the PR too: only its machine's
    // failed read keeps the reviewer from deciding.
    let head = queue.pull(1).head;
    let owner = queue.owner(second, 1).await;
    let someone = SpaceId::from("reviewer");
    review(
        second.0,
        &owner,
        ReviewTarget::Workspace,
        &someone,
        &head,
        false,
    )
    .await;
    let reviewer = queue.owner(first, 2).await;
    review(
        first.0,
        &reviewer,
        queue.pull_target(1),
        &reviewer,
        &head,
        false,
    )
    .await;
    queue.label(1, USER);
    let start = Instant::now();

    drive_at(second.0, start).await;
    queue.exchange(&other);
    drive_at(first.0, start).await;

    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
}

#[tokio::test]
async fn a_member_whose_hub_went_away_lands_a_batch_after_the_last_ranks_wait() {
    let queue = Queue::new().await;
    let other = queue.network().await;
    let [(first, _), _] = queue.ranked(&other);
    queue.label(1, USER);
    let start = Instant::now();
    drive_at(first, start).await;
    let tip = queue.queue_tip();
    queue.pass(&tip, "success");

    for manager in [&queue.manager, &other.manager] {
        manager.links.shared_polls().leave();
    }
    drive_at(first, start).await;
    assert_ne!(queue.remote_ref("refs/heads/main"), Some(tip.clone()));
    // It last heard of one other machine, which would rank last after one
    // grace period.
    drive_at(first, start + rank::GRACE).await;

    assert_eq!(queue.remote_ref("refs/heads/main"), Some(tip));
}

#[tokio::test]
async fn a_machine_without_the_login_trusts_the_drivers_it_last_heard_while_the_hub_is_away() {
    let queue = Queue::new().await;
    let other = queue.network().await;
    let host = &queue._server.host;
    configure(
        &other.manager,
        &format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nagent_token = \"agent\"\n"),
    )
    .await;
    let start = Instant::now();
    drive_at(&other.manager, start).await;
    queue.exchange(&other);

    for manager in [&queue.manager, &other.manager] {
        manager.links.shared_polls().leave();
    }
    for grace_periods in 1..=3 {
        drive_at(&other.manager, start + rank::GRACE * grace_periods).await;
    }

    assert_eq!(stopped_alerts(&other.manager).await, 0);
}

/// The updates the PR's space on `manager` has heard, after a background
/// poll of its items.
async fn heard(manager: &Arc<Manager>, workspace: &crate::model::Workspace) -> Vec<Update> {
    let selector = SpaceSelector::id(&workspace.id);
    let space = (manager.links.link_space(&**manager, &selector).await).unwrap();
    let polled = manager.links.poll_space_item_activity(&**manager, &space);
    polled.await.outcome.unwrap();
    let space = Space::from(workspace.clone());
    manager.links.queued_updates(&space, None).await.unwrap()
}

#[tokio::test]
async fn the_space_of_a_pr_on_another_machine_hears_how_its_candidate_failed() {
    let queue = Queue::new().await;
    let other = queue.machine().await;
    let branch = queue.pull(1).branch;
    let workspace = (other.manager)
        .create_workspace(&other.repository, branch.as_str().into(), None, None, None)
        .await
        .unwrap();
    let url = format!("http://{}/team/repo/pulls/1", queue._server.host);
    register_watch(&other.manager, &workspace.id, &url).await;
    assert_eq!(heard(&other.manager, &workspace).await, []);
    // On a moved default branch, the candidate is a new commit, not the
    // PR's head.
    queue.push_commit("refs/heads/main", "moved");
    queue.label(1, USER);
    queue.drive().await;
    let candidate = queue.queue_tip();
    let log = "test queue::lands ... FAILED\ntest queue::waits ... ok\n🏁  Job failed\n";
    queue.fail(&candidate, 7, "Test", log);
    let host = format!("http://{}", queue._server.host);

    queue.drive().await;

    let updates = heard(&other.manager, &workspace).await;
    let comments: Vec<&Update> = (updates.iter())
        .filter(|update| update.kind == UpdateKind::Comment)
        .collect();
    assert_eq!(comments.len(), 1, "{updates:?}");
    let message = &comments[0].message;
    assert!(
        message.contains(&format!("as candidate {candidate}"))
            && message.contains(&format!("({host}/team/repo/actions/runs/7/jobs/0)"))
            && message.contains("failed step: `Test`; failed tests: `queue::lands`.")
            && !message.contains("<!--"),
        "{message}"
    );
}

impl Queue {
    /// Starts Actions run `number` on `commit`, as a push of the queue
    /// branch does.
    fn start_run(&self, number: u64, commit: &str, status: &'static str) {
        let run = QueueRun {
            commit: commit.to_owned(),
            status,
        };
        self.state.lock().unwrap().queue_runs.insert(number, run);
    }

    fn run_status(&self, number: u64) -> &'static str {
        self.state.lock().unwrap().queue_runs[&number].status
    }
}

#[tokio::test]
async fn a_deleted_batchs_unfinished_runs_are_cancelled_and_finished_ones_stay() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.drive().await;
    let tip = queue.queue_tip();
    for (number, status) in [(7, "success"), (8, "running"), (9, "waiting")] {
        queue.start_run(number, &tip, status);
    }
    queue.drive().await;
    assert_eq!(queue.run_status(8), "running");

    queue.unlabel_by_user(1);
    queue.drive().await;

    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);
    let statuses = [7, 8, 9].map(|number| queue.run_status(number));
    assert_eq!(statuses, ["success", "cancelled", "cancelled"]);
}

#[tokio::test]
async fn a_pr_labelled_again_after_its_run_was_cancelled_lands() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.drive().await;
    let tip = queue.queue_tip();
    // The PR sits on main's head, so its candidate is its own head commit.
    assert_eq!(tip, queue.pull(1).head);
    queue.start_run(7, &tip, "running");
    queue.unlabel_by_user(1);
    queue.drive().await;
    assert_eq!(queue.run_status(7), "cancelled");

    queue.label(1, USER);
    queue.drive().await;
    assert_eq!(queue.queue_tip(), tip);
    assert!(queue.comments_on(1).is_empty());

    queue.start_run(8, &tip, "running");
    queue.pass(&tip, "success");
    queue.drive().await;
    assert_eq!(queue.remote_ref("refs/heads/main"), Some(tip));
    assert_eq!(queue.run_status(8), "running");
}

#[tokio::test]
async fn a_pr_that_left_for_a_cancelled_check_is_tested_anew_once_labelled_again() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.drive().await;
    let tip = queue.queue_tip();
    queue.start_run(7, &tip, "cancelled");
    let job = "/team/repo/actions/runs/7/jobs/0".to_owned();
    let status = (CHECK.to_owned(), "cancelled".to_owned(), job);
    (queue.state.lock().unwrap().statuses).insert(tip.clone(), vec![status]);
    queue.drive().await;
    assert!(queue.pull(1).labels.is_empty());
    let [comment] = &queue.comments_on(1)[..] else {
        panic!("one comment: {:?}", queue.comments_on(1));
    };
    assert!(
        comment.contains("was cancelled. Add the `merge` label again to queue it."),
        "{comment}"
    );

    queue.label(1, USER);
    queue.drive().await;
    queue.drive().await;
    assert_eq!(queue.queue_tip(), tip);
    assert_eq!(queue.pull(1).labels, ["merge"]);

    queue.start_run(8, &tip, "running");
    queue.pass(&tip, "success");
    queue.drive().await;
    assert_eq!(queue.remote_ref("refs/heads/main"), Some(tip));
}

#[tokio::test]
async fn a_round_that_cannot_list_the_runs_changes_nothing() {
    let queue = Queue::new().await;
    queue.label(1, USER);
    queue.drive().await;
    let tip = queue.queue_tip();
    queue.start_run(7, &tip, "running");
    queue.unlabel_by_user(1);
    queue.drive().await;
    assert_eq!(queue.run_status(7), "cancelled");

    queue.label(1, USER);
    queue.state.lock().unwrap().refuses_run_lists = true;
    queue.drive().await;
    assert_eq!(queue.remote_ref("refs/heads/shoal/queue/main"), None);

    queue.state.lock().unwrap().refuses_run_lists = false;
    queue.drive().await;
    queue.drive().await;
    assert_eq!(queue.queue_tip(), tip);
    assert!(!queue.pull(1).labels.is_empty());
    assert!(queue.comments_on(1).is_empty());
}
