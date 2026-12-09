use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use shoal_protocol::triggers::{SourceKind, WebhookRequest};
use shoal_states::states;

use crate::{span::Span, time::UnixTime};

pub mod filter;
pub mod input;
pub(crate) mod launch;
pub(crate) mod path;
pub mod pull_request;
pub(crate) mod template;
pub mod timer;
pub mod unowned_issue;
pub mod webhook;

use filter::Condition;
use input::Input;
use launch::LaunchKeys;
use pull_request::PullRequest;
use template::Template;
use timer::{ClockTime, Day, Timer};
use unowned_issue::UnownedIssue;
use webhook::Webhook;

pub(crate) const KEY_WINDOW: Span = Span::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub struct Trigger {
    pub source: Source,
    pub launch: LaunchKeys,
    pub continues: bool,
    pub overlap: Overlap,
    pub filter: Vec<Condition>,
    pub key: Option<Template>,
    pub key_window: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Timer(Timer),
    Webhook(Webhook),
    UnownedIssue(UnownedIssue),
    PullRequest(PullRequest),
}

impl Source {
    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Timer(_) => SourceKind::Timer,
            Self::Webhook(_) => SourceKind::Webhook,
            Self::UnownedIssue(_) => SourceKind::UnownedIssue,
            Self::PullRequest(_) => SourceKind::PullRequest,
        }
    }

    fn overlap(&self, continues: bool) -> Overlap {
        match self {
            Self::UnownedIssue(_) | Self::PullRequest(_) => Overlap::Parallel,
            Self::Timer(_) | Self::Webhook(_) if continues => Overlap::Parallel,
            Self::Timer(_) | Self::Webhook(_) => Overlap::Skip,
        }
    }

    fn key_window(&self) -> Span {
        match self {
            Self::UnownedIssue(_) => unowned_issue::KEY_WINDOW,
            Self::PullRequest(_) => pull_request::KEY_WINDOW,
            Self::Timer(_) | Self::Webhook(_) => KEY_WINDOW,
        }
    }

    pub fn next(&self, counted_from: UnixTime, last_fired: Option<UnixTime>) -> Option<UnixTime> {
        match self {
            Self::Timer(timer) => Some(timer.next(counted_from, last_fired)),
            Self::Webhook(_) | Self::UnownedIssue(_) | Self::PullRequest(_) => None,
        }
    }

    pub fn manual_input(
        &self,
        name: &str,
        now: UnixTime,
        previous: UnixTime,
        request: Option<&WebhookRequest>,
    ) -> Result<Input> {
        match self {
            Self::Timer(_) | Self::UnownedIssue(_) | Self::PullRequest(_) if request.is_some() => {
                let kind = self.kind();
                anyhow::bail!("{name} is a {kind} trigger; a sample request is a webhook trigger's")
            }
            Self::Timer(timer) => Ok(timer.input(name, now, now, Some(previous)).into()),
            Self::Webhook(_) => Ok(webhook::input(
                name,
                request.unwrap_or(&WebhookRequest::default()),
                now,
            )),
            Self::UnownedIssue(_) => {
                anyhow::bail!("{name} fires for each issue it matches, with that issue's input")
            }
            Self::PullRequest(_) => {
                anyhow::bail!("{name} fires for each PR it matches, with that PR's input")
            }
        }
    }
}

impl Trigger {
    pub fn signing_secret(&self) -> Option<&str> {
        match &self.source {
            Source::Webhook(webhook) => {
                (webhook.signed.as_ref()).map(|signed| signed.secret.as_str())
            }
            Source::Timer(_) | Source::UnownedIssue(_) | Source::PullRequest(_) => None,
        }
    }
}

states!(
    #[derive(Default)]
    Overlap {
        #[default]
        Skip => "skip",
        Queue => "queue",
        Parallel => "parallel",
    }
);

pub type Triggers = BTreeMap<String, Trigger>;

pub(crate) fn validate(triggers: &Triggers) -> Result<()> {
    for name in triggers.keys() {
        crate::validate::lowercase_name("trigger", name)
            .with_context(|| format!("invalid trigger name: {name}"))?;
    }
    Ok(())
}

pub(crate) fn validate_global(triggers: &Triggers) -> Result<()> {
    for (name, trigger) in triggers {
        let polls = matches!(
            trigger.source,
            Source::UnownedIssue(_) | Source::PullRequest(_)
        );
        let kind = trigger.source.kind();
        anyhow::ensure!(
            !polls || trigger.launch.static_repository().is_some(),
            "trigger {name}: a global {kind} trigger needs repository, without lookups, whose items it matches"
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    on: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    every: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<ClockTimes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    days: Option<Vec<Day>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    catch_up: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signature: Option<webhook::Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signature_header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blocking: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delay: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    requested_reviewer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    consume: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pr: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority: Option<Template>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    permission: BTreeMap<String, Template>,
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    in_space: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task: Option<Template>,
    #[serde(
        default,
        rename = "continue",
        skip_serializing_if = "std::ops::Not::not"
    )]
    continues: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overlap: Option<Overlap>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    filter: Vec<Condition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<Template>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key_window: Option<Span>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum ClockTimes {
    One(ClockTime),
    Many(Vec<ClockTime>),
}

impl TryFrom<Written> for Trigger {
    type Error = anyhow::Error;

    fn try_from(written: Written) -> Result<Self> {
        refuse_keys(written.on, &written.source_keys())?;
        let source = match written.on {
            SourceKind::Timer => Source::Timer(Timer::new(
                written.every,
                written.at.map(|at| match at {
                    ClockTimes::One(time) => vec![time],
                    ClockTimes::Many(times) => times,
                }),
                written.days,
                written.timezone,
                written.catch_up,
            )?),
            SourceKind::Webhook => Source::Webhook(Webhook::new(
                written.secret,
                written.signature,
                written.signature_header,
            )?),
            SourceKind::UnownedIssue => Source::UnownedIssue(UnownedIssue::new(
                written.label,
                written.blocking,
                written.delay,
            )?),
            SourceKind::PullRequest => Source::PullRequest(PullRequest::new(
                written.label,
                written.requested_reviewer,
                written.draft,
                written.consume,
            )?),
        };
        let mut launch = LaunchKeys {
            repository: written.repository,
            agent: written.agent,
            mode: written.mode,
            model: written.model,
            effort: written.effort,
            branch: written.branch,
            base: written.base,
            issue: written.issue,
            pr: written.pr,
            name: written.name,
            priority: written.priority,
            permission: written.permission,
            in_space: written.in_space,
            task: written.task,
        };
        match source {
            Source::UnownedIssue(_) => unowned_issue::default_launch(&mut launch)?,
            Source::PullRequest(_) => pull_request::default_launch(&mut launch)?,
            Source::Timer(_) | Source::Webhook(_) => {}
        }
        launch.validate()?;
        if written.continues {
            launch.validate_continues()?;
        }
        for condition in &written.filter {
            condition.validate()?;
        }
        Ok(Self {
            continues: written.continues,
            overlap: (written.overlap).unwrap_or(source.overlap(written.continues)),
            key_window: written.key_window.unwrap_or(source.key_window()),
            source,
            launch,
            filter: written.filter,
            key: written.key,
        })
    }
}

fn refuse_keys(source: SourceKind, keys: &[(&str, bool)]) -> Result<()> {
    let taken = takes_keys(source);
    match (keys.iter()).find(|(key, set)| *set && !taken.contains(key)) {
        Some((key, _)) => anyhow::bail!("{key} does not apply to on = \"{source}\""),
        None => Ok(()),
    }
}

fn takes_keys(source: SourceKind) -> &'static [&'static str] {
    match source {
        SourceKind::Timer => &["every", "at", "days", "timezone", "catch_up"],
        SourceKind::Webhook => &["secret", "signature", "signature_header"],
        SourceKind::UnownedIssue => &["label", "blocking", "delay"],
        SourceKind::PullRequest => &["label", "requested_reviewer", "draft", "consume"],
    }
}

impl Written {
    fn source_keys(&self) -> [(&'static str, bool); 14] {
        [
            ("every", self.every.is_some()),
            ("at", self.at.is_some()),
            ("days", self.days.is_some()),
            ("timezone", self.timezone.is_some()),
            ("catch_up", self.catch_up.is_some()),
            ("secret", self.secret.is_some()),
            ("signature", self.signature.is_some()),
            ("signature_header", self.signature_header.is_some()),
            ("label", self.label.is_some()),
            ("blocking", self.blocking.is_some()),
            ("delay", self.delay.is_some()),
            ("requested_reviewer", self.requested_reviewer.is_some()),
            ("draft", self.draft.is_some()),
            ("consume", self.consume.is_some()),
        ]
    }
}

impl From<Trigger> for Written {
    fn from(trigger: Trigger) -> Self {
        let source = SourceKeys::from(trigger.source);
        let launch = trigger.launch;
        Self {
            on: source.on,
            every: source.every,
            at: source.at,
            days: source.days,
            timezone: source.timezone,
            catch_up: source.catch_up,
            secret: source.secret,
            signature: source.signature,
            signature_header: source.signature_header,
            label: source.label,
            blocking: source.blocking,
            delay: source.delay,
            requested_reviewer: source.requested_reviewer,
            draft: source.draft,
            consume: source.consume,
            repository: launch.repository,
            agent: launch.agent,
            mode: launch.mode,
            model: launch.model,
            effort: launch.effort,
            branch: launch.branch,
            base: launch.base,
            issue: launch.issue,
            pr: launch.pr,
            name: launch.name,
            priority: launch.priority,
            permission: launch.permission,
            in_space: launch.in_space,
            task: launch.task,
            continues: trigger.continues,
            overlap: Some(trigger.overlap),
            filter: trigger.filter,
            key: trigger.key,
            key_window: Some(trigger.key_window),
        }
    }
}

struct SourceKeys {
    on: SourceKind,
    every: Option<Span>,
    at: Option<ClockTimes>,
    days: Option<Vec<Day>>,
    timezone: Option<String>,
    catch_up: Option<Span>,
    secret: Option<String>,
    signature: Option<webhook::Scheme>,
    signature_header: Option<String>,
    label: Option<String>,
    blocking: Option<bool>,
    delay: Option<Span>,
    requested_reviewer: Option<String>,
    draft: Option<bool>,
    consume: Option<bool>,
}

impl From<Source> for SourceKeys {
    fn from(source: Source) -> Self {
        let mut keys = Self {
            on: source.kind(),
            every: None,
            at: None,
            days: None,
            timezone: None,
            catch_up: None,
            secret: None,
            signature: None,
            signature_header: None,
            label: None,
            blocking: None,
            delay: None,
            requested_reviewer: None,
            draft: None,
            consume: None,
        };
        match source {
            Source::Timer(timer) => {
                match timer.schedule {
                    timer::Schedule::Every(every) => keys.every = Some(every),
                    timer::Schedule::At { times, days } => {
                        keys.at = Some(ClockTimes::Many(times));
                        keys.days = (days != Day::ALL).then_some(days);
                    }
                }
                keys.timezone = timer.timezone;
                keys.catch_up = Some(timer.catch_up);
            }
            Source::Webhook(webhook) => {
                (keys.secret, keys.signature, keys.signature_header) = webhook.written();
            }
            Source::UnownedIssue(unowned) => {
                (keys.label, keys.blocking, keys.delay) = unowned.written();
            }
            Source::PullRequest(pull_request) => {
                (
                    keys.label,
                    keys.requested_reviewer,
                    keys.draft,
                    keys.consume,
                ) = pull_request.written();
            }
        }
        keys
    }
}

#[cfg(test)]
mod tests;
