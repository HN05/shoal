use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{alerts, connection::Daemon};
use shoal_protocol::{
    alerts::{Alert, Cleared, Sent, Withdrawn},
    files::NewFile,
    protocol::{AlertTarget, AlertsFor, ErrorCode},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    failures::{Refused, SessionCode},
    files,
    session::Context,
};

/// The newest alerts a listing shows unless it names another limit.
const LISTED: u32 = 50;

/// Whose alerts a listing shows.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AlertsOf {
    /// A space's.
    Space { space: SpaceSelector },
    /// Every party's the caller reads.
    Every {},
}

/// List alerts, oldest first: those `of` names, else the caller's own
/// space's, or the user's for a caller without one. A listing of one
/// party's alerts marks those it shows read, unless `keep_unread`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub of: Option<AlertsOf>,
    /// Only the oldest unread alerts, else the newest.
    #[serde(default)]
    pub unread: bool,
    /// The most alerts it shows, 50 unless given.
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub keep_unread: bool,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/alerts/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::alerts::list");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("of");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Alert>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Alert>> {
        let to = match self.of {
            Some(AlertsOf::Every {}) => AlertsFor::Every,
            Some(AlertsOf::Space { space }) => AlertsFor::Space {
                space: current::space(context, space).await?,
            },
            None if context.in_own_space() => AlertsFor::Space {
                space: current::own_space(context, None).await?,
            },
            None => AlertsFor::User,
        };
        let marks_read = !matches!(to, AlertsFor::Every) && !self.keep_unread;
        let daemon = &context.daemon;
        let limit = self.limit.unwrap_or(LISTED);
        let shown = alerts::list(daemon, to.clone(), self.unread, limit).await?;
        if marks_read && !shown.is_empty() {
            alerts::mark_listing_read(daemon, &to, &shown).await?;
        }
        Ok(shown)
    }
}

/// Whom an alert goes to.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Recipients {
    /// The coordinator of the caller's own space.
    Up {},
    /// The agent of a space below the caller.
    Space { space: SpaceSelector },
    /// The agents of these spaces but the sender's own, one alert that
    /// each receives, such as the members of a set `spaces/resolve_set` gave.
    Spaces { spaces: Vec<SpaceSelector> },
}

/// Send an alert: a one-way notice, with files attached by path, which a
/// relative path names from the client's working directory.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SendAlert {
    pub text: String,
    /// Up for a caller in a space of its own unless given.
    #[serde(default)]
    pub to: Option<Recipients>,
    #[serde(default)]
    pub attach: Vec<NewFile>,
    /// Wake each recipient's agent at once; else the alert waits for its
    /// next activity.
    #[serde(default)]
    pub wake: bool,
    /// The space the caller sends as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for SendAlert {
    const NAME: &'static str = "shoal/alerts/send";
    const CLIENT: Option<&'static str> = Some("shoal_client::alerts::send");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Sent;
}

impl Method for SendAlert {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Sent> {
        let to = target(context, self.to).await?;
        let from = match self.from {
            Some(from) => Some(current::space(context, from).await?),
            None if context.in_own_space() => Some(current::own_space(context, None).await?),
            None => None,
        };
        let attachments = files::attached(context, self.attach)?;
        let written_in = current::written_in(context);
        alerts::send(to, from, written_in, self.text, attachments, self.wake)
            .send(&context.daemon)
            .await
    }
}

async fn target<D: Daemon>(
    context: &Context<D>,
    recipients: Option<Recipients>,
) -> anyhow::Result<AlertTarget> {
    Ok(match recipients {
        Some(Recipients::Up {}) => AlertTarget::Up,
        None if context.in_own_space() => AlertTarget::Up,
        None => {
            return Err(Refused {
                code: SessionCode::InvalidTarget,
                message: "a caller without a space of its own names the recipients: a space \
                          or several"
                    .into(),
            }
            .into());
        }
        Some(Recipients::Space { space }) => AlertTarget::Space {
            space: current::space(context, space).await?,
        },
        Some(Recipients::Spaces { spaces }) => {
            let mut named = Vec::with_capacity(spaces.len());
            for space in spaces {
                named.push(current::space(context, space).await?);
            }
            AlertTarget::Spaces { spaces: named }
        }
    })
}

/// Clear the user's alerts.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clear {}

impl Declaration for Clear {
    const NAME: &'static str = "shoal/alerts/clear";
    const CLIENT: Option<&'static str> = Some("shoal_client::alerts::clear");
    const EFFECT: Effect = Effect::Write;
    type Result = Cleared;
}

impl Method for Clear {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Cleared> {
        alerts::clear(&context.daemon).await
    }
}

/// Withdraw an alert the caller sent from each recipient that has not read
/// it, on every machine, or from `space` alone, which finds it on that
/// space's machine.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Withdraw {
    /// The alert's number: 7 for a7.
    pub alert: i64,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// The space the caller sent it as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for Withdraw {
    const NAME: &'static str = "shoal/alerts/withdraw";
    const CLIENT: Option<&'static str> = Some("shoal_client::alerts::withdraw");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("alert");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Withdrawn;
}

impl Method for Withdraw {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Withdrawn> {
        let space = current::optional_space(context, self.space).await?;
        let from = match self.from {
            Some(from) => Some(current::space(context, from).await?),
            None if context.in_own_space() => Some(current::own_space(context, None).await?),
            None => None,
        };
        alerts::withdraw(&context.daemon, self.alert, None, space, from).await
    }
}
