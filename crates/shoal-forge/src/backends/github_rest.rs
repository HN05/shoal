use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shoal_refs::BranchName;

use crate::{
    branches::OpenPulls,
    ci::{CiCheck, check, runs::JobShapes},
    conventions::{Lookup, Templates, draft::DraftMarker},
    items::{
        ItemShapes,
        commits::pr_commit,
        create::Head,
        discussion::{labels, login, required, text_field},
        item::{ItemRequests, ItemSteps, text, user_names},
        reaction::{Listed, ReactionShapes, Subject},
        review::reviewers::team_name,
    },
    repo::RepositoryShapes,
    transport::{
        account::Account,
        api::{Request, TransportRequests, encode},
        backend::{LoginHint, RepositoryEndpoints},
    },
};
use shoal_forge_types::activity::view::{Comment, Details, PrCommit, PrDetails};
use shoal_forge_types::{
    ForgeRepo,
    branches::OpenPull,
    capability::Supports,
    ci::JobState,
    items::{
        action::{Edit, MilestoneChange},
        create::NewPull,
        item::{Current, Item, ItemState, PrSummary},
        link::ItemKind,
    },
    numbers::{CommentId, JobId, PullNumber, RunId, RunnerId},
    raw::HttpMethod,
};

pub(crate) trait GitHubShapes {
    fn all_issues(&self) -> &'static str {
        "issues?state=all"
    }

    fn lists_inline_comments(&self) -> bool;

    fn draft_marker(&self) -> Option<&DraftMarker>;

    fn conflict(&self, mergeable: bool, _draft: bool) -> bool {
        !mergeable
    }

    fn head_branch(&self, _number: PullNumber, pull: &Value) -> Result<BranchName> {
        head_ref(pull).map(BranchName::from)
    }

    fn maintainer_edit_field(&self) -> &'static str;

    fn cleared_milestone(&self) -> Value;

    fn status_field(&self) -> &'static str;

    fn status_waits(&self, _status: &Value) -> bool {
        false
    }

    fn status_cancelled(&self, _status: &Value) -> bool {
        false
    }

    fn review_comment_path(&self, id: CommentId) -> String;
}

impl<T: GitHubShapes> ItemShapes for T {
    fn pull_resource(&self) -> &'static str {
        "pulls"
    }

    fn number_field(&self) -> &'static str {
        "number"
    }

    fn pull_commit(&self, entry: &Value) -> Result<PrCommit> {
        let commit = &entry["commit"];
        let author = commit["author"]["name"].as_str().unwrap_or_default();
        pr_commit(&entry["sha"], &commit["message"], author)
    }

    fn current(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        value: &Value,
    ) -> Result<Current> {
        if kind == ItemKind::Issue {
            ensure!(
                value["pull_request"].is_null(),
                "{} is a PR; name it {}",
                ItemKind::Issue.selector(number),
                ItemKind::Pr.selector(number)
            );
        }
        self.listed_item(repo, kind, number, value)
    }

    fn listed_item(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        value: &Value,
    ) -> Result<Current> {
        let url = repo.item_url(kind, number)?;
        let title = text(&value["title"]).context("item has no title")?;
        let state = item_state(value)?;
        let labels = value["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|label| text(&label["name"]))
            .collect();
        let pr = match kind {
            ItemKind::Issue => None,
            ItemKind::Pr => Some(PrSummary {
                head: self.head_branch(PullNumber::new(number), value)?,
                base: text(&value["base"]["ref"])
                    .map(BranchName::from)
                    .context("PR has no base branch")?,
                draft: match self.draft_marker() {
                    Some(marker) => marker.prefix_len(&title).is_some(),
                    None => value["draft"].as_bool().unwrap_or_default(),
                },
                head_commit: text(&value["head"]["sha"]).map(Into::into),
            }),
        };
        let conflict = pr
            .as_ref()
            .zip(value["mergeable"].as_bool())
            .map(|(pr, mergeable)| self.conflict(mergeable, pr.draft));
        Ok(Current {
            item: Item {
                kind,
                number,
                url,
                title,
                state,
                labels,
                assignees: user_names(&value["assignees"], "login"),
                milestone: text(&value["milestone"]["title"]),
                pr,
            },
            node_id: text(&value["node_id"]),
            head_repository: text(&value["head"]["repo"]["full_name"]),
            maintainer_edits: value[self.maintainer_edit_field()].as_bool(),
            body: text(&value["body"]).unwrap_or_default(),
            comments: value["comments"].as_u64(),
            author: text(&value["user"]["login"]),
            head_sha: text(&value["head"]["sha"]).map(Into::into),
            base_sha: text(&value["base"]["sha"]).map(Into::into),
            // GitHub also reports the test merge of an open PR here.
            merge_commit: (state == ItemState::Merged)
                .then(|| text(&value["merge_commit_sha"]))
                .flatten()
                .map(Into::into),
            conflict,
            merges_now: matches!(
                value["mergeable_state"].as_str(),
                Some("clean" | "has_hooks" | "unstable")
            ),
            reviewers: reviewers(value, repo.owner()),
            user_ids: Default::default(),
            milestone_id: None,
            merge_style: None,
            replaced_labels: Vec::new(),
        })
    }

    fn numbers_items_together(&self) -> bool {
        true
    }

    fn pull_head_ref(&self, number: PullNumber) -> Option<String> {
        Some(format!("refs/pull/{number}/head"))
    }

    fn comment(&self, repo: &ForgeRepo, item: &Item, body: &str) -> Request {
        let endpoint = repo.repo_endpoint(&format!("issues/{}/comments", item.number));
        Request::new(HttpMethod::Post, endpoint, Some(json!({ "body": body })))
    }

    fn set_state(&self, repo: &ForgeRepo, item: &Item, state: ItemState) -> Result<Request> {
        let state = if state == ItemState::Open {
            "open"
        } else {
            "closed"
        };
        Ok(Request::new(
            HttpMethod::Patch,
            repo.item_endpoint(item.kind, item.number),
            Some(json!({ "state": state })),
        ))
    }

    fn has_head(&self, _repo: &ForgeRepo, pull: &Value, head: &Head<'_>) -> bool {
        pull["head"]["ref"] == head.branch.as_str()
            && pull["head"]["repo"]["full_name"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(head.repository))
    }

    fn edit_comment(
        &self,
        repo: &ForgeRepo,
        _kind: ItemKind,
        _number: u64,
        subject: Subject,
        body: &str,
    ) -> Result<Request> {
        let comment = comment_path(subject, self).context("only a comment can be edited")?;
        Ok(Request::new(
            HttpMethod::Patch,
            repo.repo_endpoint(&comment),
            Some(json!({ "body": body })),
        ))
    }
}

impl<T: GitHubShapes> Templates for T {
    fn template_lookups(&self, kind: ItemKind) -> Vec<(&'static str, Lookup)> {
        match kind {
            ItemKind::Pr => TEMPLATE_DIRS
                .iter()
                .map(|dir| (*dir, Lookup::File("pull_request_template.md")))
                .collect(),
            ItemKind::Issue => TEMPLATE_DIRS
                .iter()
                .flat_map(|dir| {
                    [
                        (*dir, Lookup::Directory("issue_template")),
                        (*dir, Lookup::File("issue_template.md")),
                    ]
                })
                .collect(),
        }
    }
}

const TEMPLATE_DIRS: [&str; 5] = [".forgejo", ".gitea", ".github", "", "docs"];

impl<T: GitHubShapes> ReactionShapes for T {
    fn reactions_endpoint(
        &self,
        repo: &ForgeRepo,
        _kind: ItemKind,
        number: u64,
        subject: Subject,
    ) -> Result<String> {
        let endpoint = match comment_path(subject, self) {
            Some(comment) => format!("{comment}/reactions"),
            None => format!("issues/{number}/reactions"),
        };
        Ok(repo.repo_endpoint(&endpoint))
    }

    fn listed_reaction(&self, reaction: &Value) -> Result<Listed> {
        Ok(Listed {
            id: reaction["id"].clone(),
            content: text(&reaction["content"]).context("a reaction has no content")?,
            login: login(&reaction["user"]),
        })
    }

    fn add_reaction(&self, endpoint: String, content: &str) -> Result<Request> {
        Ok(Request::new(
            HttpMethod::Post,
            endpoint,
            Some(json!({ "content": content })),
        ))
    }
}

impl<T: GitHubShapes> OpenPulls for T {
    fn open_pulls_path(&self) -> &'static str {
        "pulls?state=open"
    }

    /// A deleted fork leaves its head without a repository.
    fn open_pull(&self, repo: &ForgeRepo, pull: &Value) -> Result<OpenPull> {
        let number =
            (pull["number"].as_u64()).context("the forge listed a PR without its number")?;
        let branch = |side: &str| {
            pull[side]["ref"].as_str().with_context(|| {
                let pull = ItemKind::Pr.selector(number);
                format!("the forge listed {pull} without its {side} branch")
            })
        };
        let head_repository = pull["head"]["repo"]["full_name"].as_str();
        Ok(OpenPull {
            number: PullNumber::new(number),
            head: branch("head")?.into(),
            fork: !head_repository.is_some_and(|name| name.eq_ignore_ascii_case(&repo.path)),
            base: Some(branch("base")?.into()),
        })
    }

    async fn outgoing_pulls(&self, repo: &ForgeRepo, account: &Account) -> Result<Vec<OpenPull>> {
        let read = repo.read_repository(account).await?;
        let Some(parent) = read["parent"]["full_name"].as_str() else {
            return Ok(Vec::new());
        };
        let parent = ForgeRepo::on(repo.kind(), repo.host.clone(), parent, repo.web_scheme())?;
        let listed = (parent.pages(account, &parent.repo_endpoint(self.open_pulls_path()))).await?;
        let mut outgoing = Vec::new();
        for pull in &listed {
            let pull = self.open_pull(repo, pull)?;
            if !pull.fork {
                outgoing.push(OpenPull { base: None, ..pull });
            }
        }
        Ok(outgoing)
    }
}

impl<T: GitHubShapes + Supports> JobShapes for T {
    fn rerun_job_endpoint(&self, job: JobId) -> Result<String> {
        Ok(format!("actions/jobs/{job}/rerun"))
    }

    /// The run's API ID, not its number, names it here.
    fn job_run_path(&self, id: RunId) -> Result<String> {
        Ok(format!("actions/runs/{id}"))
    }

    fn delete_runner(&self, repo: &ForgeRepo, id: RunnerId) -> Result<Request> {
        let endpoint = repo.repo_endpoint(&format!("actions/runners/{id}"));
        Ok(Request::new(HttpMethod::Delete, endpoint, None))
    }
}

impl<T: GitHubShapes> RepositoryEndpoints for T {
    fn repo_endpoint(&self, repo: &ForgeRepo, path: &str) -> String {
        format!("repos/{}/{path}", repo.path)
    }
}

impl<T: GitHubShapes> RepositoryShapes for T {
    async fn pushable(&self, repo: &ForgeRepo, account: &Account) -> Result<bool> {
        let read = repo
            .send(account, &Request::get(format!("repos/{}", repo.path)))
            .await
            .hint_login(&repo.kind())?;
        Ok(read["permissions"]["push"] == true)
    }
}

pub(crate) fn details(item: &Value, kind: ItemKind, number: u64, owner: &str) -> Result<Details> {
    ensure!(
        item["number"] == number,
        "the forge returned a different item"
    );
    let pr = match kind {
        ItemKind::Issue => {
            ensure!(
                item["pull_request"].is_null(),
                "{} is a PR, not an issue",
                ItemKind::Issue.selector(number)
            );
            None
        }
        ItemKind::Pr => Some(PrDetails {
            reviewers: reviewers(item, owner),
            ..PrDetails::read(
                &item["head"]["ref"],
                &item["base"]["ref"],
                item["draft"].as_bool().unwrap_or_default(),
            )?
        }),
    };
    Ok(Details {
        number,
        title: required(&item["title"], "title")?,
        state: item_state(item)?,
        author: login(&item["user"]),
        created_at: text_field(&item["created_at"]),
        labels: labels(&item["labels"]),
        assignees: user_names(&item["assignees"], "login"),
        milestone: text(&item["milestone"]["title"]),
        body: text_field(&item["body"]),
        pr,
        comments: None,
        reviews: None,
        reactions: Vec::new(),
        dependencies: None,
    })
}

/// Forgejo also lists those with a verdict; GitHub names a team by its slug.
fn reviewers(item: &Value, owner: &str) -> Vec<String> {
    let list = |field: &str| item[field].as_array().into_iter().flatten();
    let users =
        list("requested_reviewers").filter_map(|user| user["login"].as_str().map(str::to_owned));
    let teams = list("requested_teams")
        .chain(list("requested_reviewers_teams"))
        .filter_map(|team| {
            let name = team["slug"].as_str().or(team["name"].as_str())?;
            Some(format!("{owner}/{name}"))
        });
    users.chain(teams).collect()
}

pub(crate) fn comments(comments: &[Value]) -> Vec<Comment> {
    comments
        .iter()
        .map(|comment| Comment {
            id: CommentId::new(comment["id"].as_u64().unwrap_or_default()),
            post: None,
            author: login(&comment["user"]),
            created_at: text_field(&comment["created_at"]),
            body: text_field(&comment["body"]),
            reactions: Vec::new(),
        })
        .collect()
}

/// A merged PR still reports `closed`.
fn item_state(value: &Value) -> Result<ItemState> {
    let merged =
        value["merged"].as_bool().unwrap_or_default() || value["merged_at"].as_str().is_some();
    Ok(match (text(&value["state"]).as_deref(), merged) {
        (_, true) => ItemState::Merged,
        (Some("open"), _) => ItemState::Open,
        (Some("closed"), _) => ItemState::Closed,
        (state, _) => anyhow::bail!("unrecognized item state {state:?}"),
    })
}

pub(crate) async fn behind(
    repo: &ForgeRepo,
    account: &Account,
    number: PullNumber,
    compare: impl FnOnce(&str, &str) -> String,
    field: &str,
) -> Result<Option<u64>> {
    let pull = repo.read(account, ItemKind::Pr, number.get()).await?;
    let (ItemState::Open, Some(pr), Some(head)) = (pull.item.state, &pull.item.pr, &pull.head_sha)
    else {
        return Ok(None);
    };
    let path = compare(&encode(pr.base.as_str(), true), head.as_str());
    comparison_count(repo, account, &path, field)
        .await
        .map(Some)
}

async fn comparison_count(
    repo: &ForgeRepo,
    account: &Account,
    path: &str,
    field: &str,
) -> Result<u64> {
    let comparison = repo
        .send(account, &Request::get(repo.repo_endpoint(path)))
        .await?;
    comparison[field]
        .as_u64()
        .context("the forge did not report how far the head is behind")
}

pub(crate) fn head_ref(pull: &Value) -> Result<String> {
    text(&pull["head"]["ref"]).context("PR has no head branch")
}

/// Only GitHub's GraphQL API changes draft state a forge keeps outside the
/// title.
pub(crate) fn edit(
    repo: &ForgeRepo,
    current: &Current,
    edit: &Edit,
    forge: &impl GitHubShapes,
) -> Result<Vec<Request>> {
    let item = &current.item;
    let mut requests = Vec::new();
    let mut fields = serde_json::Map::new();
    let mut title = edit.title.clone();
    let draft = draft_change(current, edit);
    // Where the title keeps draft state, a new title carries it too.
    if let (Some(pr), Some(marker)) = (&item.pr, forge.draft_marker())
        && (title.is_some() || draft.is_some())
    {
        let current = title.as_deref().unwrap_or(&item.title);
        title = Some(marker.draft_title(current, draft.unwrap_or(pr.draft)));
    }
    if let Some(title) = title {
        fields.insert("title".into(), title.into());
    }
    if let Some(body) = &edit.body {
        fields.insert("body".into(), body.clone().into());
    }
    if let Some(base) = &edit.base {
        fields.insert("base".into(), base.as_str().into());
    }
    let assignment = assignment_fields(current, edit, forge)?;
    // Only the issue endpoint changes a PR's assignees and milestone.
    let issue_fields = match item.kind {
        ItemKind::Issue => {
            fields.extend(assignment);
            serde_json::Map::new()
        }
        ItemKind::Pr => assignment,
    };
    for (endpoint, fields) in [
        (repo.item_endpoint(item.kind, item.number), fields),
        (
            repo.item_endpoint(ItemKind::Issue, item.number),
            issue_fields,
        ),
    ] {
        if !fields.is_empty() {
            requests.push(Request::new(
                HttpMethod::Patch,
                endpoint,
                Some(fields.into()),
            ));
        }
    }
    if !edit.add_labels.is_empty() || !edit.remove_labels.is_empty() {
        // Replacing the set takes label names on both forges.
        let mut labels: Vec<_> = item
            .labels
            .iter()
            .filter(|label| {
                !edit.remove_labels.contains(label) && !current.replaced_labels.contains(label)
            })
            .cloned()
            .collect();
        for label in &edit.add_labels {
            if !labels.contains(label) {
                labels.push(label.clone());
            }
        }
        requests.push(Request::new(
            HttpMethod::Put,
            repo.repo_endpoint(&format!("issues/{}/labels", item.number)),
            Some(json!({ "labels": labels })),
        ));
    }
    let reviewers = repo.repo_endpoint(&format!("pulls/{}/requested_reviewers", item.number));
    for (method, reviewers_list) in [
        (HttpMethod::Post, &edit.add_reviewers),
        (HttpMethod::Delete, &edit.remove_reviewers),
    ] {
        if !reviewers_list.is_empty() {
            requests.push(Request::new(
                method,
                reviewers.clone(),
                Some(review_requests(reviewers_list)),
            ));
        }
    }
    Ok(requests)
}

fn assignment_fields(
    current: &Current,
    edit: &Edit,
    forge: &impl GitHubShapes,
) -> Result<serde_json::Map<String, Value>> {
    let mut fields = serde_json::Map::new();
    if edit.assigns() {
        let assignees = edit.assignees_after(&current.item.assignees);
        fields.insert("assignees".into(), assignees.into());
    }
    let milestone = match &edit.milestone {
        None => return Ok(fields),
        Some(MilestoneChange::Set(title)) => current
            .milestone_id
            .with_context(|| format!("milestone {title} was not looked up"))?
            .into(),
        Some(MilestoneChange::Clear) => forge.cleared_milestone(),
    };
    fields.insert("milestone".into(), milestone);
    Ok(fields)
}

fn review_requests(names: &[String]) -> Value {
    let mut users = Vec::new();
    let mut teams = Vec::new();
    for name in names {
        match team_name(name) {
            Some((_, team)) => teams.push(team),
            None => users.push(name.as_str()),
        }
    }
    json!({ "reviewers": users, "team_reviewers": teams })
}

pub(crate) fn draft_change(current: &Current, edit: &Edit) -> Option<bool> {
    edit.draft.filter(|draft| {
        current
            .item
            .pr
            .as_ref()
            .is_some_and(|pr| pr.draft != *draft)
    })
}

pub(crate) async fn create_fork(
    repo: &ForgeRepo,
    account: &crate::transport::account::Account,
) -> Result<String> {
    let request = Request::new(
        HttpMethod::Post,
        repo.repo_endpoint("forks"),
        Some(json!({})),
    );
    let fork = repo
        .send(account, &request)
        .await
        .context("could not fork the repository")?;
    full_name(&fork)
}

pub(crate) fn full_name(repository: &Value) -> Result<String> {
    text(&repository["full_name"]).context("the forge did not report the repository's name")
}

pub(crate) fn head_spec(pull: &NewPull) -> String {
    match &pull.head_repository {
        Some(repository) => {
            let head = Head {
                repository,
                branch: &pull.head,
            };
            format!("{}:{}", head.owner(), head.branch)
        }
        None => pull.head.to_string(),
    }
}

pub(crate) fn commit_statuses(combined: &Value, forge: &impl GitHubShapes) -> Result<Vec<CiCheck>> {
    let statuses = match &combined["statuses"] {
        Value::Null => &[][..],
        statuses => statuses.as_array().context("invalid commit statuses")?,
    };
    ensure!(
        combined["total_count"].as_u64() == Some(statuses.len() as u64),
        "the forge returned a partial page of commit statuses"
    );
    statuses
        .iter()
        .map(|status| {
            let state = match status[forge.status_field()].as_str() {
                Some("pending") if forge.status_waits(status) => JobState::Waiting,
                Some("pending") => JobState::Running,
                Some("failure") if forge.status_cancelled(status) => JobState::Cancelled,
                Some("failure" | "error") => JobState::Failed,
                Some("success" | "warning" | "skipped") => JobState::Finished,
                _ => anyhow::bail!("unknown commit status state"),
            };
            check(status, "context", state, "target_url")
        })
        .collect()
}

mod changes;
mod statuses;

#[cfg(test)]
mod tests;

fn comment_path(subject: Subject, forge: &impl GitHubShapes) -> Option<String> {
    match subject {
        Subject::Item => None,
        Subject::Comment(id) => Some(format!("issues/comments/{id}")),
        Subject::ReviewComment(id) => Some(forge.review_comment_path(id)),
    }
}

pub(crate) async fn own_login(repo: &ForgeRepo, account: &Account) -> Result<String> {
    let user = repo.send(account, &Request::get("user".into())).await?;
    text(&user["login"]).context("the forge did not report your login")
}
