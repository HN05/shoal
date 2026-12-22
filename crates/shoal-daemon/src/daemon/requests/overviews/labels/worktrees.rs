use super::*;
use futures_util::{StreamExt, stream};
use shoal_daemon_base::callers::reach::worktrees::Decision;
use shoal_store::workspace_records::{WorkspaceKind, WorkspaceRow};

impl Inventory<'_> {
    pub(super) async fn worktrees(
        &self,
        word: &str,
        report: &mut Report,
        states: bool,
    ) -> Result<()> {
        let rows: Vec<_> = self
            .manager
            .store
            .state()
            .all::<WorkspaceKind>()
            .cloned()
            .collect();
        let mut visible = Vec::new();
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
                visible.push(worktree(selector, row, states));
            }
        }
        let mut groups = stream::iter(visible).buffered(4);
        while let Some((group, incomplete)) = groups.next().await {
            if incomplete {
                report.partial.push(group.selector.clone());
            }
            report.entities.push(group);
        }
        Ok(())
    }
}

async fn worktree(selector: String, row: WorkspaceRow, states: bool) -> (Group, bool) {
    let mut incomplete = false;
    let mut group = Group::new(selector, Owner::Worktree, Sources::default());
    group.labels.extend(&row.record.labels, Source::Record);
    if !states {
        return (group, false);
    }
    if row.record.copy.is_some() {
        group.state("replica");
    }
    if row.git_dir().is_some() {
        let head = shoal_git::head_and_branch(&row.path);
        let status = shoal_git::status::porcelain(&row.path);
        let (branch, status) = tokio::join!(head, status);
        if branch.is_err() || status.is_err() {
            incomplete = true;
        }
        if matches!(branch, Ok((_, None))) {
            group.state("detached");
        }
        if let Ok(status) = status {
            group.state(if status.is_empty() { "clean" } else { "dirty" });
        }
    }
    (group, incomplete)
}
