//! A daemon for the resolver's tests: machine m1 runs spaces 3 and 6 of
//! repository 12, and machine m2 space 5, below space 3 as space 6 is.
//! The caller reads every space but 4. Space 8 is the task space of a
//! CI job that waits on m1. A space of m1 has its worktree at
//! `/work/<id>`, and repository 12 its checkout at [`CHECKOUT`].
use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use futures_util::future::{BoxFuture, FutureExt as _};
use serde_json::json;
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::PullRequest;
use shoal_forge_types::activity::status::{CheckResult, PrStatus, ReviewState, StatusRead};
use shoal_forge_types::ci::JobState;
use shoal_forge_types::ci::check_state::CheckState;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::ci::run_view::RunJob;
use shoal_forge_types::items::item::Item;
use shoal_forge_types::items::link::{ItemKind as ForgeKind, LinkKind};
use shoal_forge_types::items::list::StateFilter;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::alerts::Sender;
use shoal_protocol::alerts::{Alert, AlertRecipient};
use shoal_protocol::approvals::{ApprovalRequest, OutsideReach};
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::model::{Relation, SpaceTask};
use shoal_protocol::reach::Question;
use shoal_protocol::reviews::ReviewId;
use shoal_protocol::status_lines::QueuePlace;
use shoal_protocol::threads::{Holder, PartyNumber, Post, Thread, ThreadKind, ThreadSpace};
use shoal_protocol::time::UnixTime;

use crate::daemon::{
    Alerts, Daemon, Forge, FoundMachine, FoundRepository, FoundSpace, Listed, Machines, Measured,
    Numbered, NumberedItems, Place, Reach, Reached, RegisteredRepository, Reported, Repositories,
    Reviews, SpaceFacts, Spaces, TaskFacts,
};

pub(crate) struct StandIn {
    pub spaces: Vec<SpaceFacts>,
    pub tasks: Vec<(SpaceNumber, TaskFacts)>,
    pub unreachable: Option<String>,
    pub threads: HashMap<SpaceId, Vec<Thread>>,
    /// Threads older than their space's listing shows.
    pub older_threads: Vec<Thread>,
    /// Whether listing the forge's issues and PRs fails.
    pub forge_down: bool,
    pub unread: Vec<SpaceFacts>,
    pub machines: Vec<FoundMachine>,
    /// What this machine measures when a figure is read.
    pub measured: Measured,
    pub repositories: Vec<RegisteredRepository>,
    pub numbered: HashMap<ItemNumber, ItemKind>,
    pub items: Vec<Item>,
    /// Each issue's sub-issues.
    pub sub_issues: HashMap<u64, Vec<ItemRef>>,
    pub runs: Vec<Run>,
    pub alerts: Vec<Alert>,
    /// Each workspace's reviews by their numbers there.
    pub reviews: HashMap<(SpaceId, u32), ReviewId>,
    /// The workspaces whose reviews another machine keeps.
    pub reviews_elsewhere: Vec<SpaceId>,
    /// The PRs the merge queue holds, in queue order.
    pub queued: Vec<u64>,
    /// The error a read of the merge queue fails with, when it fails.
    pub queue_error: Option<&'static str>,
    /// The queued PRs in the queue's batch.
    pub in_batch: Vec<u64>,
    /// The open PRs whose conflicts the forge has not worked out.
    pub untried_merges: Vec<u64>,
    /// The error reads of PRs' checks fail with, when they fail.
    pub checks_error: Option<&'static str>,
}

pub(crate) const FORGE: &str = "https://forge.example/team/shoal";

pub(crate) const CHECKOUT: &str = "/checkouts/shoal";

const HERE: &str = "m-one";

pub(crate) fn url(kind: LinkKind, number: u64) -> ItemRef {
    let route = match kind {
        LinkKind::Issue => "issues",
        LinkKind::Pr => "pulls",
        LinkKind::Ci => "actions/runs",
    };
    ItemRef::parse_kind(kind, &format!("{FORGE}/{route}/{number}")).unwrap()
}

fn issue_url(number: u64) -> ItemRef {
    url(LinkKind::Issue, number)
}

fn unregistered_run() -> ItemRef {
    let url = "https://forge.example/team/elsewhere/actions/runs/5";
    ItemRef::parse_kind(LinkKind::Ci, url).unwrap()
}

fn site_issue(number: u64) -> ItemRef {
    let url = format!("https://forge.example/team/site/issues/{number}");
    ItemRef::parse_kind(LinkKind::Issue, &url).unwrap()
}

fn space(id: &str, number: u32, machine: &str, status: ListStatus) -> SpaceFacts {
    SpaceFacts {
        labels: Default::default(),
        id: SpaceId::from(id.to_owned()),
        number: SpaceNumber::new(number),
        name: id.into(),
        parent: SpaceId::root(),
        machine: Some(MemberId::from(machine.to_owned())),
        repository: Some(RepositoryNumber::new(12)),
        branch: None,
        state: None,
        status,
        links: Vec::new(),
        worktree: true,
        mode: None,
        priority: shoal_protocol::priority::Priority::default(),
        agent: None,
        blockers: Vec::new(),
        reported: None,
    }
}

fn waiting_job() -> TaskFacts {
    TaskFacts {
        id: SpaceId::from("job".to_owned()),
        name: "ci-test".into(),
        task: SpaceTask::CiJob,
        status: ListStatus::Queued,
    }
}

fn machine(id: &str, number: u32, online: bool) -> FoundMachine {
    FoundMachine {
        id: MemberId::from(id.to_owned()),
        name: id.into(),
        online,
        place: Place::Network {
            number: MemberNumber::new(number),
            reported: Measured::default(),
        },
    }
}

fn pr(number: u64, state: &str, head: &str, base: &str) -> Item {
    serde_json::from_value(json!({
        "kind": "pr",
        "number": number,
        "url": url(LinkKind::Pr, number).to_string(),
        "title": format!("PR {number}"),
        "state": state,
        "labels": [],
        "pr": { "head": head, "base": base, "draft": false },
    }))
    .unwrap()
}

fn issue(number: u64, state: &str) -> Item {
    serde_json::from_value(json!({
        "kind": "issue",
        "number": number,
        "url": url(LinkKind::Issue, number).to_string(),
        "title": format!("Issue {number}"),
        "state": state,
        "labels": [],
    }))
    .unwrap()
}

pub(crate) fn run(number: u64, state: &str, branch: &str, pull: Option<u64>) -> Run {
    serde_json::from_value(json!({
        "url": url(LinkKind::Ci, number).to_string(),
        "branch": branch,
        "workflow": "ci.yml",
        "pull": pull,
        "state": state,
    }))
    .unwrap()
}

fn fork_run(number: u64, branch: &str) -> Run {
    let mut run = run(number, "finished", branch, None);
    run.fork = true;
    run
}

fn alert(number: i64, space: &str, read: bool) -> Alert {
    serde_json::from_value(json!({
        "id": number,
        "seq": number,
        "created_at": 0,
        "kind": "message",
        "sender": "space",
        "space_id": space,
        "message": "hello",
        "read": read,
    }))
    .unwrap()
}

fn alert_naming_four(number: i64, space: &str) -> Alert {
    let four = json!({
        "written": "s4", "selector": "s4", "total": 1,
        "entities": [{"selector": "s4", "kind": "space", "name": "four", "state": "working"}],
    });
    Alert {
        message: "Rebase onto [[s4]]\nThen push".into(),
        references: vec![serde_json::from_value(four).expect("a mention's JSON reads back")],
        ..alert(number, space, true)
    }
}

/// The alert `number` from the space `from` as the members of a set received
/// it: `to` names each member, and whether it read the alert.
pub(crate) fn alert_to_set(number: i64, from: &str, to: &[(&str, u32, bool)]) -> Vec<Alert> {
    (to.iter())
        .map(|&(id, space, read)| Alert {
            recipient: Some(AlertRecipient {
                number: Some(space.into()),
                id: id.into(),
                name: None,
            }),
            ..alert(number, from, read)
        })
        .collect()
}

fn removed_proposal() -> ApprovalRequest {
    serde_json::from_value(json!({
        "active": true, "created_at": 0, "item": 4, "key": "a1", "lifetime": "lease",
        "name": "resource/repo/repo/devices", "reason": "Run the UI tests",
        "space_id": "nine", "space_number": 9, "space_removed": true, "status": "pending",
        "target": "resource/repo/repo/devices",
        "specification": {
            "definition": {"capacity": 1, "reason": null, "resources": {}},
            "member": "iphone", "mode": "permit",
            "repository": {"id": "repo", "path": "/src/shoal"},
        },
    }))
    .unwrap()
}

pub(crate) fn thread(number: (u32, u32), opener: &str, holder: &str) -> Thread {
    let space = |id: &str| ThreadSpace {
        id: SpaceId::from(id.to_owned()),
        name: None,
        number: None,
    };
    Thread {
        id: 1,
        number: ItemNumber {
            space: SpaceNumber::new(number.0),
            item: number.1,
        },
        space_id: SpaceId::from(opener.to_owned()),
        space: opener.into(),
        kind: ThreadKind::Question,
        finding: None,
        name: "Which database?".into(),
        opener: Sender::Space,
        opener_space: Some(space(opener)),
        numbers: Vec::new(),
        holder: Holder::Space(space(holder)),
        created_at: UnixTime::from_seconds(1),
        posts: Vec::new(),
        resolution: None,
        settling: None,
        working: false,
        held: false,
        edits: Vec::new(),
        holds: Vec::new(),
    }
}

/// Space 3 works PR 42 on branch `fix` and relates to issue 7, which
/// space 5 works and is done. Space 6 is blocked. PR 43 stacks on PR 42,
/// whose run 2765 failed, and PR 40 is merged. Space 3 numbers thread
/// s3/t2 with space 6, and takes part in s4/t9; spaces 6 and 3 both number
/// the thread s6/t1, which space 3 numbers s3/t8; space 5, on machine m2,
/// reported its thread s5/t1. Issue 7 has sub-issues 8 and 9, the closed
/// one, and 9 has sub-issue 10, whose own sub-issue loops back to 7.
pub(crate) fn stand_in() -> StandIn {
    let three = SpaceFacts {
        branch: Some("fix".into()),
        links: vec![
            (Relation::Assigned, url(LinkKind::Pr, 42)),
            (Relation::Related, url(LinkKind::Issue, 7)),
            (Relation::Related, unregistered_run()),
        ],
        ..space("three", 3, "m-one", ListStatus::Working)
    };
    let five = SpaceFacts {
        parent: three.id.clone(),
        links: vec![(Relation::Assigned, url(LinkKind::Issue, 7))],
        reported: Some(Reported {
            threads: vec![thread((5, 1), "five", "three")],
            approvals: Vec::new(),
        }),
        ..space("five", 5, "m-two", ListStatus::Finished)
    };
    let seven = SpaceFacts {
        repository: Some(RepositoryNumber::new(9)),
        links: vec![(Relation::Assigned, site_issue(7))],
        reported: Some(Reported {
            threads: Vec::new(),
            approvals: Vec::new(),
        }),
        ..space("seven", 7, "m-two", ListStatus::Working)
    };
    let six = SpaceFacts {
        parent: three.id.clone(),
        ..space("six", 6, "m-one", ListStatus::Blocked)
    };
    let number = |space, item| ItemNumber {
        space: SpaceNumber::new(space),
        item,
    };
    let shared = Thread {
        numbers: [("six", (6, 1)), ("three", (3, 8))]
            .map(|(space, (space_number, item))| PartyNumber {
                space_id: SpaceId::from(space.to_owned()),
                number: number(space_number, item),
            })
            .into(),
        posts: vec![post(1, "Ship on Friday?")],
        ..thread((6, 1), "six", "three")
    };
    let threads = HashMap::from([
        (
            three.id.clone(),
            vec![
                Thread {
                    posts: vec![post_naming_four(1, "Postgres like [[s4]]?")],
                    ..thread((3, 2), "three", "six")
                },
                thread((4, 9), "four", "three"),
                shared.clone().read_by(Some(&three.id)),
            ],
        ),
        (six.id.clone(), vec![shared]),
    ]);
    StandIn {
        spaces: vec![three, five, six, seven],
        tasks: vec![(SpaceNumber::new(8), waiting_job())],
        unreachable: None,
        threads,
        older_threads: Vec::new(),
        forge_down: false,
        unread: vec![space("four", 4, "m-one", ListStatus::Working)],
        machines: vec![machine("m-one", 1, true), machine("m-two", 2, false)],
        measured: Measured::default(),
        repositories: vec![
            RegisteredRepository {
                repository: FoundRepository {
                    id: RepositoryId::from("repo".to_owned()),
                    number: RepositoryNumber::new(12),
                    name: "shoal".into(),
                },
                origin: Some(format!("{FORGE}.git")),
                machines: vec![MemberId::from("m-one".to_owned())],
                here: true,
            },
            RegisteredRepository {
                repository: FoundRepository {
                    id: RepositoryId::from("elsewhere".to_owned()),
                    number: RepositoryNumber::new(9),
                    name: "site".into(),
                },
                origin: Some("https://forge.example/team/site.git".to_owned()),
                machines: vec![MemberId::from("m-two".to_owned())],
                here: false,
            },
        ],
        numbered: HashMap::from([
            (number(3, 2), ItemKind::Thread),
            (number(3, 5), ItemKind::Approval),
            (number(3, 8), ItemKind::Thread),
            (number(6, 1), ItemKind::Thread),
        ]),
        items: vec![
            pr(43, "open", "fix-ui", "fix"),
            pr(42, "open", "fix", "main"),
            pr(40, "merged", "old", "main"),
            pr(44, "open", "fix", "main"),
            issue(7, "open"),
            issue(8, "open"),
            issue(9, "closed"),
            issue(10, "open"),
            issue(11, "open"),
        ],
        sub_issues: HashMap::from([
            (7, vec![issue_url(8), issue_url(9)]),
            (9, vec![issue_url(10)]),
            (10, vec![issue_url(7)]),
            (11, vec![site_issue(3), issue_url(8)]),
        ]),
        runs: vec![
            fork_run(2767, "fix"),
            run(2766, "running", "fix-ui", Some(43)),
            run(2765, "failed", "fix", Some(42)),
        ],
        alerts: vec![
            alert(8, "five", false),
            alert(7, "three", true),
            alert_naming_four(9, "five"),
        ],
        reviews: HashMap::from([
            ((SpaceId::from("three".to_owned()), 1), ReviewId(30)),
            ((SpaceId::from("three".to_owned()), 2), ReviewId(31)),
        ]),
        reviews_elsewhere: Vec::new(),
        queued: Vec::new(),
        queue_error: None,
        in_batch: Vec::new(),
        untried_merges: Vec::new(),
        checks_error: None,
    }
}

/// The post `number` of a thread, which says `text`.
fn post(number: u32, text: &str) -> Post {
    let post = serde_json::json!({
        "id": 40 + number, "number": number, "created_at": 1, "sender": "space", "text": text,
        "space": {"id": "six", "number": 6},
    });
    serde_json::from_value(post).expect("a post's JSON reads back")
}

/// The post `number` of a thread, whose `text` references space 4 as
/// `[[s4]]`.
fn post_naming_four(number: u32, text: &str) -> Post {
    let four = serde_json::json!({
        "target": "entities", "written": "s4", "selector": "s4", "total": 1,
        "entities": [{"selector": "s4", "kind": "space", "name": "four", "state": "working"}],
    });
    let references = vec![serde_json::from_value(four).expect("a reference's JSON reads back")];
    Post {
        references,
        ..post(number, text)
    }
}

impl StandIn {
    fn found(&self, facts: &SpaceFacts) -> FoundSpace {
        FoundSpace {
            id: facts.id.clone(),
            number: facts.number,
            name: facts.name.clone(),
            repository: Some(RepositoryId::from("repo".to_owned())),
        }
    }

    fn every_space(&self) -> impl Iterator<Item = &SpaceFacts> {
        self.spaces.iter().chain(&self.unread)
    }

    fn spaces_here(&self) -> impl Iterator<Item = &SpaceFacts> {
        (self.every_space()).filter(|space| space.machine.as_ref().is_some_and(|m| m == HERE))
    }

    fn queue(&self) -> Result<&[u64]> {
        match self.queue_error {
            Some(error) => Err(anyhow::anyhow!(error)),
            None => Ok(&self.queued),
        }
    }

    fn task_numbered(&self, number: SpaceNumber) -> Option<&TaskFacts> {
        let mut tasks = self.tasks.iter();
        tasks
            .find(|(task, _)| *task == number)
            .map(|(_, task)| task)
    }
}

fn complete<T>(members: Vec<T>) -> Listed<T> {
    Listed {
        members,
        complete: true,
    }
}

fn ready<'a, T: Send + 'a>(value: T) -> BoxFuture<'a, Result<T>> {
    std::future::ready(Ok(value)).boxed()
}

impl Daemon for StandIn {
    fn spaces(&self) -> &dyn Spaces {
        self
    }
    fn reach(&self) -> &dyn Reach {
        self
    }
    fn machines(&self) -> &dyn Machines {
        self
    }
    fn repositories(&self) -> &dyn Repositories {
        self
    }
    fn numbered_items(&self) -> &dyn NumberedItems {
        self
    }
    fn alerts(&self) -> &dyn Alerts {
        self
    }
    fn reviews(&self) -> &dyn Reviews {
        self
    }
    fn forge(&self) -> &dyn Forge {
        self
    }
}

impl Spaces for StandIn {
    fn readable<'a>(&'a self, _: &'a Caller) -> BoxFuture<'a, Result<Reached<SpaceFacts>>> {
        ready(Reached {
            members: self.spaces.clone(),
            unreachable: self.unreachable.clone(),
        })
    }

    /// Refuses a task's space, as the daemon's lookup does.
    fn numbered(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<FoundSpace>>> {
        if let Some(task) = self.task_numbered(number) {
            return std::future::ready(Err(task.task.refusal(number))).boxed();
        }
        let found = self.every_space().find(|space| space.number == number);
        ready(found.map(|facts| self.found(facts)))
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<FoundSpace>>> {
        let found = self.every_space().find(|space| &space.id == id);
        ready(found.map(|facts| self.found(facts)))
    }

    fn facts<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceFacts>>> {
        ready(self.spaces_here().find(|space| &space.id == id).cloned())
    }

    fn task(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<TaskFacts>>> {
        ready(self.task_numbered(number).cloned())
    }

    fn at_directory<'a>(
        &'a self,
        directory: &'a Path,
    ) -> BoxFuture<'a, Result<Option<FoundSpace>>> {
        let worktree = |space: &SpaceFacts| Path::new("/work").join(space.id.as_str());
        let holding = self
            .spaces_here()
            .filter(|space| directory.starts_with(worktree(space)));
        let innermost = holding.max_by_key(|space| worktree(space).components().count());
        ready(innermost.map(|facts| self.found(facts)))
    }
}

impl Reach for StandIn {
    fn ensure_reads<'a>(
        &'a self,
        _: &'a Caller,
        id: &'a SpaceId,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        let unread = self.unread.iter().any(|space| &space.id == id);
        let asking = OutsideReach::asking(Question::Read, id.clone(), &message);
        std::future::ready(match unread {
            true => Err(asking.into()),
            false => Ok(()),
        })
        .boxed()
    }
}

impl Machines for StandIn {
    fn numbered(&self, number: MemberNumber) -> BoxFuture<'_, Result<Option<FoundMachine>>> {
        let found = self
            .machines
            .iter()
            .find(|machine| machine.number() == Some(number));
        ready(found.cloned())
    }

    fn here(&self) -> BoxFuture<'_, Result<MemberId>> {
        ready(MemberId::from(HERE.to_owned()))
    }

    fn machines(&self) -> BoxFuture<'_, Result<Vec<FoundMachine>>> {
        ready(self.machines.clone())
    }

    fn measure(&self) -> BoxFuture<'_, Result<Measured>> {
        ready(self.measured.clone())
    }
}

impl Repositories for StandIn {
    fn registered(&self) -> BoxFuture<'_, Result<Reached<RegisteredRepository>>> {
        ready(Reached {
            members: self.repositories.clone(),
            unreachable: self.unreachable.clone(),
        })
    }

    fn numbered(&self, number: RepositoryNumber) -> BoxFuture<'_, Result<Option<FoundRepository>>> {
        let here = (self.repositories.iter()).filter(|found| found.here);
        let found = here
            .into_iter()
            .find(|found| found.repository.number == number);
        ready(found.map(|found| found.repository.clone()))
    }

    fn at_directory<'a>(
        &'a self,
        directory: &'a Path,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>> {
        let here = (self.repositories.iter()).find(|found| found.here);
        let found = here.filter(|_| directory.starts_with(CHECKOUT));
        ready(found.map(|found| found.repository.clone()))
    }

    fn repository<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>> {
        let found = (self.repositories.iter()).find(|found| &found.repository.id == id);
        ready(found.map(|found| found.repository.clone()))
    }

    fn item<'a>(
        &'a self,
        _: &'a RepositoryId,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>> {
        ready(url(kind, number))
    }

    fn item_at<'a>(
        &'a self,
        origin: &'a str,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>> {
        let forge = origin.trim_end_matches(".git");
        let route = match kind {
            LinkKind::Issue => "issues",
            LinkKind::Pr => "pulls",
            LinkKind::Ci => "actions/runs",
        };
        std::future::ready(ItemRef::parse_kind(
            kind,
            &format!("{forge}/{route}/{number}"),
        ))
        .boxed()
    }
}

impl NumberedItems for StandIn {
    fn readable_kind<'a>(
        &'a self,
        _: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Option<ItemKind>>> {
        ready(self.numbered.get(&number).copied())
    }

    fn threads<'a>(
        &'a self,
        _: &'a Caller,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Listed<Thread>>> {
        let reported = self
            .spaces
            .iter()
            .any(|space| &space.id == id && space.reported.is_some());
        assert!(
            !reported,
            "{id} runs on another machine, which lists its threads"
        );
        ready(complete(self.threads.get(id).cloned().unwrap_or_default()))
    }

    /// Each thread its holder's listing names, older ones included.
    fn thread<'a>(&'a self, _: &'a Caller, number: ItemNumber) -> BoxFuture<'a, Result<Thread>> {
        let mut threads = self.threads.values().flatten().chain(&self.older_threads);
        let found = threads.find(|thread| thread.number == number).cloned();
        std::future::ready(found.ok_or_else(|| anyhow::anyhow!("no thread {number:?}"))).boxed()
    }

    fn approvals<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>> {
        ready(Vec::new())
    }

    /// Approval request s9/ap4, whose space was removed.
    fn approval(&self, number: ItemNumber) -> BoxFuture<'_, Result<ApprovalRequest>> {
        let removed = ItemNumber {
            space: SpaceNumber::new(9),
            item: 4,
        };
        let found = (number == removed).then(removed_proposal);
        std::future::ready(found.ok_or_else(|| anyhow::anyhow!("no approval {number:?}"))).boxed()
    }
}

impl Reviews for StandIn {
    /// Each review the stand-in numbers is a finished review of its
    /// workspace's committed work.
    fn numbered<'a>(
        &'a self,
        _: &'a Caller,
        space: &'a SpaceId,
        number: u32,
    ) -> BoxFuture<'a, Result<Numbered>> {
        if self.reviews_elsewhere.contains(space) {
            return ready(Numbered::Elsewhere);
        }
        let numbered = self.reviews.get(&(space.clone(), number)).map(|id| {
            let review = serde_json::from_value(serde_json::json!({
                "id": id, "number": number, "workspace_id": space, "workspace": space,
                "target": {"kind": "workspace"}, "author": {"by": "user"},
                "state": "finished", "created_at": 0,
            }));
            Numbered::Here(Box::new(review.expect("a review of committed work reads")))
        });
        ready(numbered.unwrap_or(Numbered::Absent))
    }
}

impl Alerts for StandIn {
    fn holds<'a>(&'a self, _: &'a Caller, number: u64) -> BoxFuture<'a, Result<bool>> {
        ready(
            self.alerts
                .iter()
                .any(|alert| alert.id.unsigned_abs() == number),
        )
    }

    fn held<'a>(&'a self, _: &'a Caller) -> BoxFuture<'a, Result<Vec<Alert>>> {
        ready(self.alerts.clone())
    }
}

impl Forge for StandIn {
    fn items<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        kind: ForgeKind,
        state: StateFilter,
    ) -> BoxFuture<'a, Result<Listed<Item>>> {
        if self.forge_down {
            return std::future::ready(Err(anyhow::anyhow!("the forge timed out"))).boxed();
        }
        let search = shoal_forge_types::items::list::Search {
            state,
            ..shoal_forge_types::items::list::Search::every_open()
        };
        let listed = (self.items.iter())
            .filter(|item| item.kind == kind && search.includes(item.state))
            .cloned()
            .collect();
        ready(complete(listed))
    }

    fn item<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        kind: ForgeKind,
        number: u64,
    ) -> BoxFuture<'a, Result<Item>> {
        let found = self
            .items
            .iter()
            .find(|item| item.kind == kind && item.number == number);
        std::future::ready(
            found
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("no item {number}")),
        )
        .boxed()
    }

    /// Its PRs' heads are branches of repository 12, but PR 44's, which a
    /// fork names `fix` as space 3's branch is.
    fn pull<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<PullRequest>> {
        let found = (self.items.iter()).find(|item| item.number == number && item.pr.is_some());
        let pull = found.map(|item| {
            let pr = item.pr.as_ref().expect("a PR has its summary");
            serde_json::from_value(json!({
                "number": number,
                "title": item.title,
                "url": item.url.to_string(),
                "labels": [],
                "head": pr.head,
                "base": pr.base,
                "head_commit": null,
                "fork": number == 44,
                "head_ref": null,
                "head_repository": null,
                "maintainer_edits": null,
            }))
            .unwrap()
        });
        std::future::ready(pull.ok_or_else(|| anyhow::anyhow!("no PR {number}"))).boxed()
    }

    fn runs<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        pull: Option<u64>,
    ) -> BoxFuture<'a, Result<Listed<Run>>> {
        let of = |run: &&Run| pull.is_none() || run.pull.map(|pull| pull.get()) == pull;
        let runs: Vec<Run> = self.runs.iter().filter(of).cloned().collect();
        // Its forge lists one run of each PR at most, as a capped listing
        // of runs would.
        let complete = pull.is_some() || runs.len() < 2;
        ready(Listed {
            members: runs,
            complete,
        })
    }

    fn run<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Run>> {
        let found = (self.runs.iter()).find(|run| run.url.ends_with(&format!("/{number}")));
        std::future::ready(
            found
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("no run {number}")),
        )
        .boxed()
    }

    /// Each run's job `test` ends as the run does, and its job `lint`
    /// passes.
    fn run_jobs<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<RunJob>>> {
        async move {
            let run = self.run(caller, id, number).await?;
            let job = |id: u64, name: &str, state| {
                serde_json::from_value(json!({ "id": id, "name": name, "state": state })).unwrap()
            };
            Ok(vec![
                job(1, "test", run.state),
                job(2, "lint", JobState::Finished),
            ])
        }
        .boxed()
    }

    fn sub_issues<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        let children = self.sub_issues.get(&number).cloned().unwrap_or_default();
        std::future::ready(Ok(children)).boxed()
    }

    fn parent_issues<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        let parents = (self.sub_issues.iter())
            .filter(|(_, children)| children.contains(&issue_url(number)))
            .map(|(parent, _)| url(LinkKind::Issue, *parent))
            .collect();
        std::future::ready(Ok(parents)).boxed()
    }

    /// A PR's checks are its runs, each named for its workflow, and PR 42
    /// waits for changes its review requested.
    fn pr_status<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<PrStatus>> {
        let found = (self.items.iter()).find(|item| item.number == number && item.pr.is_some());
        let status = found.map(|item| {
            if let Some(error) = self.checks_error {
                let mut status = PrStatus {
                    merge_conflicts: Some(false),
                    ..PrStatus::new(item.url.clone(), Some(item.state))
                };
                status.fail(StatusRead::Checks, error.to_owned());
                return status;
            }
            let ran = |run: &&Run| run.pull.map(|pull| pull.get()) == Some(number);
            let checks = (self.runs.iter().filter(ran))
                .map(|run| CheckResult {
                    name: run.workflow.clone().unwrap_or_default(),
                    result: match run.state {
                        JobState::Failed => CheckState::Failure,
                        JobState::Finished => CheckState::Success,
                        _ => CheckState::InProgress,
                    },
                    description: None,
                })
                .collect();
            PrStatus {
                checks,
                merge_conflicts: (!self.untried_merges.contains(&number)).then_some(false),
                review: (number == 42).then_some(ReviewState::ChangesRequested),
                ..PrStatus::new(item.url.clone(), Some(item.state))
            }
        });
        std::future::ready(status.ok_or_else(|| anyhow::anyhow!("no PR {number}"))).boxed()
    }

    fn queued_prs<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, Result<Vec<u64>>> {
        std::future::ready(self.queue().map(<[u64]>::to_vec)).boxed()
    }

    fn pr_queue_place<'a>(
        &'a self,
        _: &'a RepositoryId,
        item: &'a Item,
    ) -> BoxFuture<'a, Result<Option<QueuePlace>>> {
        let place = self.queue().map(|queued| match item.number {
            number if self.in_batch.contains(&number) => Some(QueuePlace::InBatch),
            number if queued.contains(&number) => Some(QueuePlace::Queued),
            _ => None,
        });
        std::future::ready(place).boxed()
    }
}
