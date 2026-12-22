use shoal_forge_types::backends::ForgeKind;
use shoal_forge_types::items::{
    action::{Action, Edit, MergeMethod},
    item::{Item, ItemState, PrSummary},
    link::{ItemKind, LinkKind},
    reference::ItemRef,
};
use shoal_protocol::links::pull_merge::QueueChange;
use shoal_refs::CommitId;

use super::{
    QueueLabel, ensure_head, ensure_queue_runs, ensure_queueable, label_edits, queue_change,
};
use crate::merge_queue::{committed::QueueSettings, snapshot::Settings};

fn queue() -> QueueSettings {
    QueueSettings {
        label: "merge".to_owned(),
        default_branch: "main".into(),
        settings: Settings {
            batch_size: 5,
            method: MergeMethod::Squash,
            checks: vec!["ci / test".to_owned()],
        },
    }
}

fn merge(method: Option<MergeMethod>, message: Option<&str>, delete_branch: bool) -> Action {
    Action::Merge {
        method,
        message: message.map(str::to_owned),
        delete_branch,
        head: None,
    }
}

fn pull() -> ItemRef {
    ItemRef::parse_kind(LinkKind::Pr, "https://git.example.com/team/repo/pulls/12").unwrap()
}

fn item(state: ItemState, draft: bool, base: &str) -> Item {
    Item {
        kind: ItemKind::Pr,
        number: 12,
        url: pull(),
        title: "Fix".to_owned(),
        state,
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        pr: Some(PrSummary {
            head: "topic".into(),
            base: base.into(),
            draft,
            head_commit: None,
        }),
    }
}

fn labels(action: &Action) -> (Vec<String>, Vec<String>) {
    let Action::Edit(edit) = action else {
        panic!("{action:?} edits no labels");
    };
    let Edit {
        add_labels,
        remove_labels,
        ..
    } = edit.as_ref();
    (add_labels.clone(), remove_labels.clone())
}

fn edits(change: QueueChange, label: QueueLabel) -> Option<Vec<(Vec<String>, Vec<String>)>> {
    let (first, last) = label_edits(change, label, "merge")?;
    Some(first.iter().chain([&last]).map(labels).collect())
}

#[test]
fn a_merge_by_the_queues_method_queues_the_pr() {
    for method in [None, Some(MergeMethod::Squash)] {
        let change = queue_change(&merge(method, None, false), &queue()).unwrap();
        assert_eq!(change, QueueChange::Queued);
    }
    let auto = Action::AutoMerge {
        method: None,
        message: None,
        delete_branch: false,
        head: None,
    };
    assert_eq!(queue_change(&auto, &queue()).unwrap(), QueueChange::Queued);
    let cancel = queue_change(&Action::CancelAutoMerge, &queue()).unwrap();
    assert_eq!(cancel, QueueChange::Unqueued);
}

#[test]
fn a_merge_the_label_cannot_carry_is_refused() {
    let refused = [
        (merge(Some(MergeMethod::Rebase), None, false), "-X rebase"),
        (merge(None, Some("Fix"), false), "--message"),
        (merge(None, None, true), "--delete-branch"),
    ];
    for (action, flag) in refused {
        let error = queue_change(&action, &queue()).unwrap_err().to_string();
        assert!(error.starts_with(flag), "{error}");
    }
}

#[test]
fn only_an_open_ready_pr_into_the_default_branch_is_queued() {
    let main = "main".into();
    ensure_queueable(&pull(), &item(ItemState::Open, false, "main"), &main).unwrap();
    let refused = [
        (item(ItemState::Merged, false, "main"), "is merged"),
        (item(ItemState::Closed, false, "main"), "is closed"),
        (item(ItemState::Open, true, "main"), "is a draft"),
        (item(ItemState::Open, false, "fix"), "merges into fix"),
    ];
    for (item, reason) in refused {
        let error = ensure_queueable(&pull(), &item, &main).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn a_stale_label_comes_off_before_the_users_goes_on() {
    let merge = || vec!["merge".to_owned()];
    let readded = edits(QueueChange::Queued, QueueLabel::Stale);
    assert_eq!(readded, Some(vec![(vec![], merge()), (merge(), vec![])]));
    let added = edits(QueueChange::Queued, QueueLabel::Absent);
    assert_eq!(added, Some(vec![(merge(), vec![])]));
}

#[test]
fn a_label_the_queue_holds_or_one_absent_needs_no_edit() {
    assert_eq!(edits(QueueChange::Queued, QueueLabel::Holding), None);
    assert_eq!(edits(QueueChange::Unqueued, QueueLabel::Absent), None);
    for label in [QueueLabel::Stale, QueueLabel::Holding] {
        let removed = edits(QueueChange::Unqueued, label);
        assert_eq!(removed, Some(vec![(vec![], vec!["merge".to_owned()])]));
    }
}

#[test]
fn a_head_other_than_the_approved_one_is_refused() {
    let pushed = CommitId::from("pushed");
    ensure_head(&pull(), Some(&pushed), &pushed).unwrap();
    let moved = ensure_head(&pull(), Some(&pushed), &CommitId::from("approved"));
    let moved = moved.unwrap_err().to_string();
    assert!(moved.contains("moved from approved to pushed"), "{moved}");
}

#[test]
fn only_a_forge_that_can_run_the_queue_queues_a_pr() {
    ensure_queue_runs(QueueChange::Queued, ForgeKind::Forgejo).unwrap();
    let refusals = [
        (
            ForgeKind::GitHub,
            "read which head of a PR a label was added at",
        ),
        (
            ForgeKind::GitLab,
            "read which head of a PR a label was added at",
        ),
        (ForgeKind::Bitbucket, "label issues and PRs"),
    ];
    for (forge, missing) in refusals {
        let refused = ensure_queue_runs(QueueChange::Queued, forge).unwrap_err();
        let refused = format!("{refused:#}");
        assert!(
            refused.starts_with("the merge queue cannot run on "),
            "{refused}"
        );
        assert!(refused.contains(missing), "{refused}");
        assert!(
            refused.contains("turn off [merge.queue] enabled"),
            "{refused}"
        );
        ensure_queue_runs(QueueChange::Unqueued, forge).unwrap();
    }
}
