use crate::daemon::scope::Caller;

use super::forgejo_issues::Forge;
use crate::forge::items::{reference::ItemInput, sub_issue::SubIssueChanges};
use shoal_protocol::protocol::{ItemContext, RepoTarget};

impl Forge {
    /// Have the workspace add and remove sub-issues of its issue 42, by
    /// number, as `shoal issue edit` does, and list those it has after.
    async fn edit_sub_issues(&self, add: &[u64], remove: &[u64]) -> Vec<String> {
        let inputs = |numbers: &[u64]| numbers.iter().map(|n| ItemInput::Number(*n)).collect();
        let changes = SubIssueChanges {
            add: inputs(add),
            remove: inputs(remove),
        };
        let target = RepoTarget::from(ItemContext::space(self.selector()));
        let item = Some(ItemInput::Number(42));
        let edited = (self.manager.links)
            .edit_sub_issues(&*self.manager, &target, item, &changes, Caller::root())
            .await
            .unwrap();
        (edited.sub_issues.iter())
            .map(ToString::to_string)
            .collect()
    }
}

#[tokio::test]
async fn forgejo_keeps_an_issue_s_sub_issues_in_its_section() {
    let forge = Forge::new().await;
    let listed = forge.edit_sub_issues(&[12, 13], &[]).await;
    assert_eq!(listed, [forge.issue(12), forge.issue(13)]);
    assert_eq!(forge.body(42), "Intro\n\n## Sub-issues\n\n- #12\n- #13\n");
    assert_eq!(forge.edit_sub_issues(&[], &[12]).await, [forge.issue(13)]);
    assert_eq!(forge.body(42), "Intro\n\n## Sub-issues\n\n- #13\n");
}

#[tokio::test]
async fn adding_a_listed_sub_issue_leaves_the_body_alone() {
    let forge = Forge::new().await;
    forge.edit_sub_issues(&[12], &[]).await;
    forge.changes.lock().unwrap().clear();
    assert_eq!(forge.edit_sub_issues(&[12], &[]).await, [forge.issue(12)]);
    let changes = forge.changes.lock().unwrap().clone();
    assert!(changes.is_empty(), "{changes:?}");
}
