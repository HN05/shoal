use super::*;
use shoal_daemon_base::callers::reach::worktrees::Decision;
use shoal_store::workspace_records::{WorkspaceKind, WorkspaceRow};

impl Inventory<'_> {
    pub(super) async fn worktrees(&self, word: &str) -> Result<Vec<Group>> {
        let mut groups = Vec::new();
        let rows: Vec<_> = self
            .manager
            .store
            .state()
            .all::<WorkspaceKind>()
            .cloned()
            .collect();
        for row in rows {
            let selector = format!("w{}", row.worktree_number);
            if !selected(word, "w", &selector) {
                continue;
            }
            let read = self
                .manager
                .coordination
                .worktree_decision(self.manager, self.caller, &row.id, Question::Read)
                .await?;
            if read == Decision::Yes {
                groups.push(worktree(selector, &row).await);
            }
        }
        Ok(groups)
    }
}

async fn worktree(selector: String, row: &WorkspaceRow) -> Group {
    let mut group = Group::new(selector, Owner::Worktree, Sources::default());
    group.labels.extend(&row.record.labels, Source::Record);
    if row.branch().is_none() {
        group.state("detached");
    }
    if row.record.copy.is_some() {
        group.state("replica");
    }
    if row.git_dir().is_some()
        && let Ok(status) = shoal_git::status::porcelain(&row.path).await
    {
        group.state(if status.is_empty() { "clean" } else { "dirty" });
    }
    group
}
