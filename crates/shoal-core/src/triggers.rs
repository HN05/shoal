//! Triggers: a `[triggers.NAME]` table pairs a source of events with a
//! launch. A source produces firings, each with a JSON input document; the
//! filter, the templates, the key and the launch read only that document,
//! whatever its source.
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
pub(crate) mod template;
pub mod timer;
pub mod unowned_issue;
pub mod webhook;

use filter::Condition;
use input::Input;
use launch::LaunchKeys;
use template::Template;
use timer::{ClockTime, Day, Timer};
use unowned_issue::UnownedIssue;
use webhook::Webhook;

/// How long a key keeps a repeat from running when the trigger sets none.
pub(crate) const KEY_WINDOW: Span = Span::from_secs(10 * 60);

/// One `[triggers.NAME]` table, whose keys config writes flat: the
/// source's beside the launch's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub struct Trigger {
    pub source: Source,
    pub launch: LaunchKeys,
    /// Whether a firing sends its task to the agent of the live space the
    /// trigger started for the same subject, the PR or issue its launch
    /// starts on, instead of starting another.
    pub continues: bool,
    pub overlap: Overlap,
    pub filter: Vec<Condition>,
    /// What a firing is about, whose repeat within `key_window` is dropped.
    pub key: Option<Template>,
    pub key_window: Span,
}

/// Where a trigger's firings come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Timer(Timer),
    Webhook(Webhook),
    UnownedIssue(UnownedIssue),
}

impl Source {
    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Timer(_) => SourceKind::Timer,
            Self::Webhook(_) => SourceKind::Webhook,
            Self::UnownedIssue(_) => SourceKind::UnownedIssue,
        }
    }

    /// What its firings overlap as when the trigger sets no `overlap`:
    /// each issue's run is its own, so an `unowned_issue` trigger runs them
    /// in parallel, as a trigger that `continues` runs each subject's.
    fn overlap(&self, continues: bool) -> Overlap {
        match self {
            Self::UnownedIssue(_) => Overlap::Parallel,
            Self::Timer(_) | Self::Webhook(_) if continues => Overlap::Parallel,
            Self::Timer(_) | Self::Webhook(_) => Overlap::Skip,
        }
    }

    /// How long a key keeps a repeat from running when the trigger sets no
    /// `key_window`.
    fn key_window(&self) -> Span {
        match self {
            Self::UnownedIssue(_) => unowned_issue::KEY_WINDOW,
            Self::Timer(_) | Self::Webhook(_) => KEY_WINDOW,
        }
    }

    /// When it fires next, counting from `counted_from`, for a trigger that
    /// last fired at `last_fired`; none for a source that fires when an
    /// event arrives.
    pub fn next(&self, counted_from: UnixTime, last_fired: Option<UnixTime>) -> Option<UnixTime> {
        match self {
            Self::Timer(timer) => Some(timer.next(counted_from, last_fired)),
            Self::Webhook(_) | Self::UnownedIssue(_) => None,
        }
    }

    /// The input of the firing of the trigger `name` that `shoal trigger
    /// run` makes at `now`, after the firing at `previous`: a webhook's
    /// that of the sample `request`, else of an empty one, whose signature
    /// it never checks. An `unowned_issue` trigger fires once for each
    /// issue it matches instead, with that issue's input.
    pub fn manual_input(
        &self,
        name: &str,
        now: UnixTime,
        previous: UnixTime,
        request: Option<&WebhookRequest>,
    ) -> Result<Input> {
        match self {
            Self::Timer(_) | Self::UnownedIssue(_) if request.is_some() => {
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
        }
    }
}

impl Trigger {
    /// The `[secrets]` entry its requests sign with, if any.
    pub fn signing_secret(&self) -> Option<&str> {
        match &self.source {
            Source::Webhook(webhook) => {
                (webhook.signed.as_ref()).map(|signed| signed.secret.as_str())
            }
            Source::Timer(_) | Source::UnownedIssue(_) => None,
        }
    }
}

states!(
    #[derive(Default)]
    /// What a firing that would start a new space does while the space of
    /// the trigger's last run still has its agent running or queued.
    Overlap {
        /// It is dropped, and recorded as skipped.
        #[default]
        Skip => "skip",
        /// It launches once that agent stops.
        Queue => "queue",
        /// It launches at once.
        Parallel => "parallel",
    }
);

pub type Triggers = BTreeMap<String, Trigger>;

/// Refuse a trigger name `shoal trigger` could not take.
pub(crate) fn validate(triggers: &Triggers) -> Result<()> {
    for name in triggers.keys() {
        crate::validate::lowercase_name("trigger", name)
            .with_context(|| format!("invalid trigger name: {name}"))?;
    }
    Ok(())
}

/// Refuse a global `unowned_issue` trigger that names no repository whose
/// issues it matches, before any firing could.
pub(crate) fn validate_global(triggers: &Triggers) -> Result<()> {
    for (name, trigger) in triggers {
        let matches_none = matches!(trigger.source, Source::UnownedIssue(_))
            && trigger.launch.static_repository().is_none();
        anyhow::ensure!(
            !matches_none,
            "trigger {name}: a global unowned_issue trigger needs repository, without lookups, whose issues it matches"
        );
    }
    Ok(())
}

/// A `[triggers.NAME]` table as config writes it.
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

/// `at`: one time of day or a list of them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum ClockTimes {
    One(ClockTime),
    Many(Vec<ClockTime>),
}

impl TryFrom<Written> for Trigger {
    type Error = anyhow::Error;

    fn try_from(written: Written) -> Result<Self> {
        let timer_keys = [
            ("every", written.every.is_some()),
            ("at", written.at.is_some()),
            ("days", written.days.is_some()),
            ("timezone", written.timezone.is_some()),
            ("catch_up", written.catch_up.is_some()),
        ];
        let webhook_keys = [
            ("secret", written.secret.is_some()),
            ("signature", written.signature.is_some()),
            ("signature_header", written.signature_header.is_some()),
        ];
        let unowned_issue_keys = [
            ("label", written.label.is_some()),
            ("blocking", written.blocking.is_some()),
            ("delay", written.delay.is_some()),
        ];
        let source = match written.on {
            SourceKind::Timer => {
                refuse_keys(written.on, &webhook_keys)?;
                refuse_keys(written.on, &unowned_issue_keys)?;
                Source::Timer(Timer::new(
                    written.every,
                    written.at.map(|at| match at {
                        ClockTimes::One(time) => vec![time],
                        ClockTimes::Many(times) => times,
                    }),
                    written.days,
                    written.timezone,
                    written.catch_up,
                )?)
            }
            SourceKind::Webhook => {
                refuse_keys(written.on, &timer_keys)?;
                refuse_keys(written.on, &unowned_issue_keys)?;
                Source::Webhook(Webhook::new(
                    written.secret,
                    written.signature,
                    written.signature_header,
                )?)
            }
            SourceKind::UnownedIssue => {
                refuse_keys(written.on, &timer_keys)?;
                refuse_keys(written.on, &webhook_keys)?;
                Source::UnownedIssue(UnownedIssue::new(
                    written.label,
                    written.blocking,
                    written.delay,
                )?)
            }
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
        if let Source::UnownedIssue(_) = source {
            unowned_issue::default_launch(&mut launch)?;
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

/// Refuse each of `keys` that is set, which a `source` trigger takes none
/// of.
fn refuse_keys(source: SourceKind, keys: &[(&str, bool)]) -> Result<()> {
    match keys.iter().find(|(_, set)| *set) {
        Some((key, _)) => anyhow::bail!("{key} does not apply to on = \"{source}\""),
        None => Ok(()),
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

/// The keys a source writes in its trigger's table.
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
        }
        keys
    }
}

#[cfg(test)]
mod tests;
