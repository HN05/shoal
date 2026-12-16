use super::*;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use std::time::Duration;

fn taken_over(from: ContinuedFrom) -> TakenOver {
    TakenOver {
        packaged_at: UnixTime::from_seconds(10_000),
        from,
    }
}

fn note(from: ContinuedFrom, left: Left<'_>, worktree: bool) -> String {
    let now = UnixTime::from_seconds(10_000) + Duration::from_secs(30 * 60);
    taken_over_note(&taken_over(from), left, worktree, now)
}

#[test]
fn work_after_the_package_stays_only_on_a_machine_that_went_away() {
    let away = note(ContinuedFrom::Package, Left::Away("laptop"), false);
    assert!(away.contains("30m 0s ago"), "{away}");
    assert!(away.contains("stays on laptop"), "{away}");
    let handed = note(ContinuedFrom::Package, Left::HandedOver("laptop"), false);
    assert!(!handed.contains("stays"), "{handed}");
}

#[test]
fn a_worktree_hears_that_an_operation_in_progress_was_cut_off() {
    let workspace = note(ContinuedFrom::Package, Left::Away("laptop"), true);
    assert!(workspace.contains("rebase or merge"), "{workspace}");
    assert!(workspace.contains("as a checkpoint"), "{workspace}");
    let chat = note(ContinuedFrom::Package, Left::Away("laptop"), false);
    assert!(!chat.contains("rebase or merge"), "{chat}");
}

#[test]
fn a_worktree_that_continues_from_the_pushed_branch_names_it_and_the_kept_checkpoint() {
    let commit = shoal_refs::CommitId::from("0123456789abcdef0123456789abcdef01234567");
    let pushed = |kept| ContinuedFrom::PushedBranch {
        branch: "topic".into(),
        commit: commit.clone(),
        kept,
    };
    let kept = note(
        pushed(Some(CheckpointNumber::new(4))),
        Left::Away("laptop"),
        true,
    );
    assert!(kept.contains("topic as pushed"), "{kept}");
    assert!(kept.contains("commit 0123456"), "{kept}");
    assert!(kept.contains("Checkpoint 4 keeps"), "{kept}");
    let none = note(pushed(None), Left::Away("laptop"), true);
    assert!(!none.contains("Checkpoint"), "{none}");
}

#[test]
fn an_unread_pushed_branch_says_why_and_to_fetch_before_pushing() {
    let error = "could not reach origin".to_owned();
    let unchecked = note(
        ContinuedFrom::Unchecked { error },
        Left::Away("laptop"),
        true,
    );
    assert!(unchecked.contains("could not reach origin"), "{unchecked}");
    assert!(unchecked.contains("fetch the branch"), "{unchecked}");
}

#[test]
fn a_chat_that_went_away_hears_its_work_stays_without_a_checkpoint() {
    let chat = note(ContinuedFrom::Package, Left::Away("laptop"), false);
    assert!(chat.contains("stays on laptop"), "{chat}");
    assert!(!chat.contains("checkpoint"), "{chat}");
}
