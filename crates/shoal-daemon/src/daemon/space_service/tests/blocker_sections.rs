//! An issue's blockers that no dependency records, listed in the "Blocked
//! by" section of the issue on a Forgejo whose repository has dependencies
//! turned off, and in the "Blocks" section of the blocking issue: written
//! as they are added, removed as they go, and dropped when someone deletes
//! their line. A workspace's own blockers write nothing there.
use crate::daemon::scope::Caller;

use shoal_daemon_base::blockers::Lookups;
use shoal_protocol::progress::{Blocker, ProgressChange};

use super::forgejo_issues::{CLOSED, Forge};
use crate::forge::items::{
    dependency::{BlockerChange, BlockerChanges},
    reference::ItemInput,
};
use shoal_protocol::protocol::{ItemContext, RepoTarget};

impl Forge {
    async fn block(&self, blocker: Blocker) {
        let change = ProgressChange::AddBlocker {
            blocker,
            step: None,
            reason: "Needs the API".into(),
        };
        (self.manager.spaces)
            .set_progress(&*self.manager, &self.selector(), change)
            .await
            .unwrap();
    }

    /// The targets of the workspace's own blockers.
    async fn blockers(&self) -> Vec<String> {
        let progress = (self.manager.spaces.space_progress(&self.selector()))
            .await
            .unwrap();
        (progress.into_iter())
            .flat_map(|progress| progress.blockers)
            .map(|blocker| blocker.target)
            .collect()
    }

    /// Have the workspace add and remove blockers of its issue 42, by
    /// number, as `shoal issue edit` does.
    async fn edit_blockers(&self, add: &[u64], remove: &[u64]) -> Vec<BlockerChange> {
        let inputs = |numbers: &[u64]| numbers.iter().map(|n| ItemInput::Number(*n)).collect();
        let changes = BlockerChanges {
            add: inputs(add),
            remove: inputs(remove),
        };
        let target = RepoTarget::from(ItemContext::space(self.selector()));
        let item = Some(ItemInput::Number(42));
        let edited = (self.manager)
            .edit_issue_blockers(&target, item, &changes, Caller::root())
            .await
            .unwrap();
        edited
            .blockers
            .into_iter()
            .map(|blocker| blocker.change)
            .collect()
    }

    /// Write the sections of every queued item, as the writer does.
    async fn write_sections(&self) {
        let spaces = &self.manager.spaces;
        for item in spaces.queued_sections() {
            (spaces.write_item_sections(&*self.manager, &item))
                .await
                .unwrap();
        }
    }
}

#[tokio::test]
async fn a_space_s_blockers_change_nothing_on_the_forge() {
    let forge = Forge::new().await;
    forge.changes.lock().unwrap().clear();
    let run = format!("{}/actions/runs/9", forge.url);
    forge.block(Blocker::Issue(ItemInput::Number(12))).await;
    forge.block(Blocker::CiRun(run.parse().unwrap())).await;
    forge.write_sections().await;
    assert_eq!(forge.blockers().await, [forge.issue(12), run]);
    let changes = forge.changes.lock().unwrap().clone();
    assert!(changes.is_empty(), "{changes:?}");
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn removing_an_issue_s_blocker_leaves_the_space_s_blocker_on_it() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.block(Blocker::Issue(ItemInput::Number(12))).await;
    forge.write_sections().await;
    let gone = BlockerChange::Removed {
        dependency: false,
        line: true,
    };
    assert_eq!(forge.edit_blockers(&[], &[12]).await, [gone]);
    assert_eq!(forge.blockers().await, [forge.issue(12)]);
    forge.write_sections().await;
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn deleting_an_issue_s_own_line_drops_it() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.write_sections().await;
    let line = format!("- {}\n", forge.issue(12));
    let edited = forge.body(42).replace(&line, "");
    forge.bodies.lock().unwrap().insert(42, edited);
    (forge.manager.spaces)
        .clear_progress_blockers(&*forge.manager, &Lookups::new())
        .await
        .unwrap();
    forge.write_sections().await;
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn a_launch_waits_for_the_open_items_the_section_lists_that_it_can_read() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.write_sections().await;
    let line = format!("- {}\n", forge.issue(12));
    let lines = format!(
        "{line}- {}: done\n- {}/pulls/5: gone\n",
        forge.issue(CLOSED),
        forge.url
    );
    let edited = forge.body(42).replace(&line, &lines);
    forge.bodies.lock().unwrap().insert(42, edited);
    let issue = forge.issue(42).parse().unwrap();
    let blocking = (forge.manager.spaces.section_blockers(&issue))
        .await
        .unwrap();
    let blocking: Vec<_> = blocking.iter().map(|item| item.url()).collect();
    assert_eq!(blocking, [forge.issue(12)]);
}

#[tokio::test]
async fn removing_a_line_the_space_did_not_write_keeps_the_section_s_others() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.write_sections().await;
    let line = format!("- {}\n", forge.issue(12));
    let by_hand = format!("- {}: by hand\n", forge.issue(13));
    let kept = format!("- {}: by hand too\n", forge.issue(14));
    let edited = (forge.body(42)).replace(&line, &format!("{line}{by_hand}{kept}"));
    forge.bodies.lock().unwrap().insert(42, edited);
    let gone = BlockerChange::Removed {
        dependency: false,
        line: true,
    };
    assert_eq!(forge.edit_blockers(&[], &[13]).await, [gone]);
    forge.write_sections().await;
    let assigned = forge.body(42);
    assert!(assigned.contains(&format!("{line}{kept}")), "{assigned}");
    assert!(!assigned.contains(&by_hand), "{assigned}");
}
