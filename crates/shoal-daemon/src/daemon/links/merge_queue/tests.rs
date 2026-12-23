use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use shoal_forge_types::items::{
    item::{Item, ItemState},
    link::ItemKind,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{alerts::AlertKind, status_lines::QueuePlace};

use super::forge::{self, AGENT, Pull, Shared, USER, label_event, push_event};
use crate::daemon::{
    Manager,
    test_support::{configure, git, git_with_identity, manager},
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
        let host = server.host.clone();
        configure(
            &manager,
            &format!(
                "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n\
                 agent_token = \"agent\"\n"
            ),
        )
        .await;
        let checkout = root.path().join("repo");
        git(root.path(), &["clone", "--quiet", remote_url, "repo"]);
        let origin = format!("http://{host}/team/repo");
        git(&checkout, &["remote", "set-url", "origin", &origin]);
        let repository = (manager.repositories)
            .register(checkout.to_str().unwrap().into(), None, None)
            .await
            .unwrap()
            .id;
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
        self.manager.links.drive_merge_queues(&*self.manager).await;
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

impl Queue {
    async fn stopped_alerts(&self) -> usize {
        let alerts = self.manager.notifications.list(false, 20).await.unwrap();
        (alerts.iter())
            .filter(|alert| alert.kind == AlertKind::MergeQueueStopped)
            .count()
    }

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
    assert_eq!(queue.stopped_alerts().await, 1);

    queue.set_refuses_marks(false);
    queue.drive().await;

    let pull = queue.pull(1);
    assert_eq!(pull.merge_commit.as_deref(), Some(tip.as_str()));
    assert!(pull.labels.is_empty(), "{pull:?}");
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
