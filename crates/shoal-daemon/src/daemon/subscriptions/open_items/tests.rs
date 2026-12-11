use std::path::Path;

use super::*;
use shoal_protocol::{
    forge::items::{
        item::{Item, ItemState},
        link::ItemKind,
    },
    model::LinkedItem,
    time::UnixTime,
};

const ISSUE: &str = "https://forge.example/team/repo/issues/7";
const PR: &str = "https://forge.example/team/repo/pull/8";

fn item(kind: ItemKind, url: &str) -> Item {
    let url: ItemRef = url.parse().unwrap();
    Item {
        kind,
        number: url.number().get(),
        url,
        title: "Fix the login".into(),
        state: ItemState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        pr: None,
    }
}

fn repository() -> RepositoryId {
    "repo".parse().unwrap()
}

fn listed() -> Vec<(RepositoryId, OpenItems)> {
    let items = vec![item(ItemKind::Issue, ISSUE), item(ItemKind::Pr, PR)];
    vec![(
        repository(),
        OpenItems::read(items, UnixTime::from_seconds(60)),
    )]
}

/// The chat `id`, which links `issue` as assigned and `pr` as related.
fn linking(id: &str, issue: &str, pr: &str) -> Space {
    let mut space = shoal_protocol::test_support::chat(id, Some("repo"), "chat", Path::new("/r"));
    let linked = |url: &str| LinkedItem {
        url: url.parse().unwrap(),
        title: None,
    };
    space.links.issues.push(linked(issue));
    space.links.related.push(linked(pr));
    space
}

/// A queued launch `id` of a new space below `parent`, which waits for
/// `blocker` and for disk space.
fn entry(id: &str, parent: &str, blocker: &str) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "kind": "launch",
        "repository_id": "repo",
        "name": "fix-login",
        "agent": "claude",
        "issue_title": "Fix the login",
        "state": "queued",
        "position": 1,
        "created_at": 0,
        "space_id": null,
        "queued_by": parent,
        "blockers": [blocker],
        "wait": {"state": "held", "held_by": {"reason": "disk"}},
    }))
    .unwrap()
}

fn open_item<'a>(records: &'a [Record], url: &str) -> &'a OpenItem {
    (records.iter())
        .find_map(|record| match record {
            Record::OpenItem(open) if open.item.url.url() == url => Some(&**open),
            _ => None,
        })
        .unwrap()
}

#[test]
fn each_repository_reports_when_its_items_were_read() {
    let state = ShoalState {
        spaces: &[],
        queued: Vec::new(),
        entries: &[],
        blocking: HashMap::new(),
        every_space: true,
    };
    let failed = OpenItems::default().failed("no user_token for forge.example".into());
    let followed = [listed(), vec![("other".parse().unwrap(), failed)]].concat();

    let records = records(&followed, &state);

    let read: Vec<_> = (records.iter())
        .filter_map(|record| match record {
            Record::OpenItems(read) => Some((read.read_at, read.error.as_deref())),
            _ => None,
        })
        .collect();
    assert_eq!(
        read,
        [
            (Some(UnixTime::from_seconds(60)), None),
            (None, Some("no user_token for forge.example")),
        ]
    );
}

#[test]
fn an_item_names_the_spaces_that_link_it_and_how() {
    let spaces = [linking("work", ISSUE, PR)];
    let state = ShoalState {
        spaces: &spaces,
        queued: Vec::new(),
        entries: &[],
        blocking: HashMap::new(),
        every_space: true,
    };

    let records = records(&listed(), &state);

    let issue = open_item(&records, ISSUE);
    assert_eq!(issue.spaces.len(), 1);
    assert_eq!(issue.spaces[0].relation, Relation::Assigned);
    assert_eq!(
        open_item(&records, PR).spaces[0].relation,
        Relation::Related
    );
}

#[test]
fn an_item_names_the_queued_launches_that_start_on_it_with_their_blockers() {
    let entries = [entry("q1", "elsewhere", "#3")];
    let state = ShoalState {
        spaces: &[],
        queued: vec![(
            entries[0].id.clone(),
            PlannedItem::Url(ISSUE.parse().unwrap()),
        )],
        entries: &entries,
        blocking: HashMap::new(),
        every_space: true,
    };

    let records = records(&listed(), &state);

    let queued = &open_item(&records, ISSUE).queued;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].entry, entries[0].id);
    assert_eq!(queued[0].blockers, ["#3"]);
    assert_eq!(queued[0].held_by, Some(shoal_protocol::model::HeldBy::Disk));
    assert!(open_item(&records, PR).queued.is_empty());
}

#[test]
fn a_scoped_caller_sees_only_what_its_spaces_queue_and_block() {
    let spaces = [linking("mine", PR, PR)];
    let entries = [entry("q1", "mine", "#3"), entry("q2", "theirs", "#4")];
    let issue: ItemRef = ISSUE.parse().unwrap();
    let mine: SpaceId = "mine".parse().unwrap();
    let theirs: SpaceId = "theirs".parse().unwrap();
    let state = ShoalState {
        spaces: &spaces,
        queued: (entries.iter())
            .map(|entry| (entry.id.clone(), PlannedItem::Url(issue.clone())))
            .collect(),
        entries: &entries,
        blocking: [(issue, vec![mine.clone(), theirs])].into(),
        every_space: false,
    };

    let records = records(&listed(), &state);

    let open = open_item(&records, ISSUE);
    let queued: Vec<_> = open.queued.iter().map(|queued| &queued.entry).collect();
    assert_eq!(queued, [&entries[0].id]);
    assert_eq!(open.blocks, [mine]);
}

#[test]
fn a_queued_launch_names_a_pr_of_its_repository_by_number() {
    let entries = [entry("q1", "elsewhere", "#3")];
    let state = ShoalState {
        spaces: &[],
        queued: vec![(entries[0].id.clone(), PlannedItem::PrNumber(8))],
        entries: &entries,
        blocking: HashMap::new(),
        every_space: true,
    };
    let other: RepositoryId = "other".parse().unwrap();
    let elsewhere = vec![(other, listed()[0].1.clone())];

    let records = records(&[listed(), elsewhere].concat(), &state);

    let queued: Vec<_> = (records.iter())
        .filter_map(|record| match record {
            Record::OpenItem(open) if !open.queued.is_empty() => {
                Some((open.repository_id.to_string(), open.item.number))
            }
            _ => None,
        })
        .collect();
    assert_eq!(queued, [("repo".to_owned(), 8)]);
}
