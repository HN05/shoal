//! How a launch's row keeps the start it plans, in the agent queue and among
//! failed launches alike: the launch's permissions, source and issue labels
//! in records of their own, its agent, mode and issue title in the row's
//! record, and the rest as the JSON of a [`StoredStart`].
use std::collections::BTreeMap;

use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::launches::LaunchSource;
use shoal_store::narrowings::NarrowingRecord;
use shoal_store::records::Json;

use crate::agent::{Agent, ModelChoice};
use crate::config::modes::ModeName;
use crate::forge::items::reference::{ItemInput, ItemRef};
use crate::model::QueuedStart;
use crate::protocol::operations::{LaunchIssue, QueuedLaunch};

shoal_store::stored_record! {
    /// The start a launch plans, as its row keeps it beside the columns the
    /// queue reads.
    pub PlanRecord(StoredStart) in agent_queue.plan;
    samples = tests::plans();
}

shoal_store::stored_record! {
    /// The start a failed launch planned.
    pub FailedPlan(StoredStart) in failed_launches.plan;
    schema = crate::SCHEMA;
    samples = tests::plans();
}

shoal_store::stored_record! {
    /// The labels of the issue a launch works on.
    pub IssueLabels(Vec<String>) in agent_queue.issue_labels;
    samples = issue_labels();
}

shoal_store::stored_record! {
    /// The labels of the issue a failed launch works on.
    pub FailedIssueLabels(Vec<String>) in failed_launches.issue_labels;
    schema = crate::SCHEMA;
    samples = issue_labels();
}

/// Labels as a launch keeps them, which take every part of their shape.
#[cfg(test)]
fn issue_labels() -> Vec<Vec<String>> {
    vec![vec!["bug".into(), "area/daemon".into()], Vec::new()]
}

shoal_store::stored_record! {
    /// The variables a launch's caller ran with, which its agent starts
    /// with.
    pub LaunchEnv(BTreeMap<String, String>) in agent_queue.env;
    samples = environments();
}

shoal_store::stored_record! {
    /// The variables a failed launch's caller ran with.
    pub FailedEnv(BTreeMap<String, String>) in failed_launches.env;
    schema = crate::SCHEMA;
    samples = environments();
}

/// Environments as a launch keeps them, which take every part of their
/// shape.
#[cfg(test)]
fn environments() -> Vec<BTreeMap<String, String>> {
    vec![
        [("TERM".to_owned(), "xterm".to_owned())].into(),
        BTreeMap::new(),
    ]
}

shoal_store::stored_record! {
    /// What made a launch.
    pub SourceRecord(StoredSource) in agent_queue.source;
    samples = sources();
}

shoal_store::stored_record! {
    /// What made a failed launch.
    pub FailedSource(StoredSource) in failed_launches.source;
    schema = crate::SCHEMA;
    samples = sources();
}

/// Sources as a launch keeps them, which take every part of their shape.
#[cfg(test)]
fn sources() -> Vec<StoredSource> {
    vec![
        StoredSource::Manual,
        StoredSource::Trigger {
            name: "nightly".into(),
        },
    ]
}

/// What a launch's row keeps of the start it plans: its columns, and the
/// agent, mode and issue title its record keeps.
pub struct PlannedColumns {
    pub fields: PlannedFields,
    pub narrowing: Option<Json<NarrowingRecord>>,
    pub issue_labels: Json<IssueLabels>,
    pub source: Option<Json<SourceRecord>>,
    pub plan: Json<PlanRecord>,
}

impl PlannedColumns {
    /// The columns that keep `start`.
    pub fn of(start: &QueuedStart) -> Self {
        let QueuedStart { launch, pr } = start;
        let QueuedLaunch {
            agent,
            prompt,
            mode,
            narrowing,
            model,
            args,
            fork,
            issue,
            run,
            env,
            now,
            here,
            replace,
            source,
            // The row keeps what the role decided: its placement blocker and
            // whether it starts at once.
            pooled: _,
        } = launch;
        let stored = StoredStart {
            launch: StoredLaunch {
                prompt: prompt.clone(),
                model: model.clone(),
                args: args.clone(),
                fork: fork.clone(),
                issue: issue.as_ref().map(|issue| issue.url.clone()),
                run: run.clone(),
                env: env.clone(),
                now: *now,
                here: *here,
                replace: *replace,
            },
            pr: pr.clone(),
        };
        let labels = issue.as_ref().map_or(&[][..], |issue| &issue.labels);
        Self {
            fields: PlannedFields {
                agent: agent.clone(),
                mode: mode.clone(),
                issue_title: issue.as_ref().map(|issue| issue.title.clone()),
            },
            narrowing: shoal_store::narrowing_column(narrowing),
            issue_labels: Json::new(labels.to_vec()),
            source: source
                .as_ref()
                .map(|source| Json::new(StoredSource::of(source))),
            plan: Json::new(stored),
        }
    }
}

/// What a launch plans that its row keeps in its record.
pub struct PlannedFields {
    pub agent: Agent,
    pub mode: Option<ModeName>,
    pub issue_title: Option<String>,
}

/// The start the launch's `row` plans, from its columns, its plan, which a
/// restore's or a job's lacks, and the `fields` its record keeps.
pub fn planned_start(row: &Row<'_>, fields: PlannedFields) -> rusqlite::Result<QueuedStart> {
    let PlannedFields {
        agent,
        mode,
        issue_title,
    } = fields;
    let stored = (row.get::<_, Option<Json<PlanRecord>>>("plan")?)
        .ok_or_else(|| missing(row, "plan"))?
        .into_inner();
    let StoredLaunch {
        prompt,
        model,
        args,
        fork,
        issue,
        run,
        env,
        now,
        here,
        replace,
    } = stored.launch;
    let labels = (row.get::<_, Option<Json<IssueLabels>>>("issue_labels")?)
        .map(Json::into_inner)
        .unwrap_or_default();
    let issue = match issue {
        Some(url) => Some(LaunchIssue {
            url,
            title: issue_title.ok_or_else(|| missing(row, "record"))?,
            labels,
        }),
        None => None,
    };
    let launch = QueuedLaunch {
        agent,
        prompt,
        mode,
        narrowing: shoal_store::narrowing(row, "narrowing")?,
        model,
        args,
        fork,
        issue,
        run,
        env,
        now,
        here,
        replace,
        source: (row.get::<_, Option<Json<SourceRecord>>>("source")?).map(StoredSource::source),
        pooled: None,
    };
    Ok(QueuedStart {
        launch,
        pr: stored.pr,
    })
}

/// The issue the launch's `row` starts on, if any.
pub fn planned_issue(row: &Row<'_>) -> rusqlite::Result<Option<ItemRef>> {
    let stored = row.get::<_, Option<Json<PlanRecord>>>("plan")?;
    Ok(stored.and_then(|stored| stored.into_inner().launch.issue))
}

/// The issue or PR a queued launch starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedItem {
    Url(ItemRef),
    /// A PR of the launch's repository, by its number.
    PrNumber(u64),
}

/// The issue the launch's `row` starts on, and its PR.
pub fn planned_items(row: &Row<'_>) -> rusqlite::Result<Vec<PlannedItem>> {
    let Some(stored) = row.get::<_, Option<Json<PlanRecord>>>("plan")? else {
        return Ok(Vec::new());
    };
    let StoredStart { launch, pr } = stored.into_inner();
    let pr = pr.map(|pr| match pr {
        ItemInput::Url(url) => PlannedItem::Url(url),
        ItemInput::Number(number) => PlannedItem::PrNumber(number),
    });
    Ok((launch.issue.map(PlannedItem::Url).into_iter())
        .chain(pr)
        .collect())
}

/// The error of `row`'s empty `column`, which the start it plans needs.
fn missing(row: &Row<'_>, column: &str) -> rusqlite::Error {
    let index = row.as_ref().column_index(column).unwrap_or_default();
    rusqlite::Error::InvalidColumnType(index, column.into(), rusqlite::types::Type::Null)
}

/// What a launch's row keeps as JSON of the start it plans.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredStart {
    launch: StoredLaunch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pr: Option<ItemInput>,
}

/// What a launch's row keeps as JSON of its [`QueuedLaunch`].
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredLaunch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
    #[serde(default, skip_serializing_if = "ModelChoice::is_empty")]
    model: ModelChoice,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fork: Option<AgentSessionId>,
    /// The URL of the issue it works on, whose title and labels the row's
    /// columns hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue: Option<ItemRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<ItemRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    now: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    here: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    replace: bool,
}

/// What a launch's row keeps of its [`LaunchSource`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StoredSource {
    Manual,
    Trigger { name: String },
}

/// What made a launch, as the JSON text of its `source` column holds it;
/// refused when this build cannot read it.
pub fn read_source(text: &str) -> serde_json::Result<LaunchSource> {
    Json::<SourceRecord>::decode(text).map(|stored| StoredSource::source(Json::new(stored)))
}

/// The labels the JSON text of a launch's `issue_labels` column holds;
/// refused when this build cannot read them.
pub fn read_labels(text: &str) -> serde_json::Result<Vec<String>> {
    Json::<IssueLabels>::decode(text)
}

impl StoredSource {
    fn of(source: &LaunchSource) -> Self {
        match source.clone() {
            LaunchSource::Manual => Self::Manual,
            LaunchSource::Trigger { name } => Self::Trigger { name },
        }
    }

    fn source(stored: Json<SourceRecord>) -> LaunchSource {
        match stored.into_inner() {
            Self::Manual => LaunchSource::Manual,
            Self::Trigger { name } => LaunchSource::Trigger { name },
        }
    }
}

#[cfg(test)]
mod tests;
