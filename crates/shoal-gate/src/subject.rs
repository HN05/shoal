use shoal_refs::BranchName;

use crate::{git, model::Space};
use shoal_protocol::approvals::{ApprovalRequest, Specification};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Change,
    Issues(Option<String>),
    Ref(String),
}

impl Subject {
    pub async fn in_space(request: &ApprovalRequest, space: &Space) -> Self {
        let branch = space
            .worktree()
            .and_then(|workspace| Some((workspace, workspace.branch()?)));
        let pushed = match branch {
            Some((workspace, branch)) => Some(
                (git::push_target(&workspace.path, branch).await)
                    .map_or_else(|_| branch.clone(), |target| target.branch),
            ),
            None => None,
        };
        Self::of(request, pushed.as_ref())
    }

    pub fn of(request: &ApprovalRequest, branch: Option<&BranchName>) -> Self {
        match &request.specification {
            Specification::Issue(issue) => Self::Issues(issue.repository.clone()),
            Specification::Push(push)
                if branch.is_none_or(|branch| push.short_destination() != branch.as_str()) =>
            {
                Self::Ref(push.request_name())
            }
            _ => Self::Change,
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Change => "change".to_owned(),
            Self::Issues(None) => "issues".to_owned(),
            Self::Issues(Some(repository)) => format!("issues {repository}"),
            Self::Ref(name) => format!("ref {name}"),
        }
    }

    pub fn follows_commits(&self) -> bool {
        !matches!(self, Self::Issues(_))
    }
}

pub fn action(request: &ApprovalRequest) -> String {
    let bound = match &request.specification {
        Specification::Issue(issue) => serde_json::json!([issue.repository, issue.issue.title]),
        Specification::Pull(pull) => serde_json::json!([
            pull.pull.title,
            pull.pull.body,
            pull.pull.labels,
            pull.commit,
            pull.push
                .as_ref()
                .map(|push| (&push.destination, &push.commit))
        ]),
        Specification::Push(push) => {
            serde_json::json!([push.request_name(), push.commit, push.replaces])
        }
        Specification::Merge(merge) => {
            serde_json::json!([
                merge.branch,
                merge.head,
                merge.method,
                merge.message,
                merge.push,
                merge.unpushed
            ])
        }
        Specification::Unmerge(unmerge) => serde_json::json!([unmerge.merge]),
        other => serde_json::json!([other.to_string()]),
    };
    format!("{} {bound}", request.target)
}

#[cfg(test)]
mod tests;
