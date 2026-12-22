use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{delivery_ids::DeliveryId, member_ids::MemberId, space_ids::SpaceId};

use crate::{
    alerts::AlertKind, config::permissions::Permissions, files::SentFile, space_names::SpaceName,
    time::UnixTime,
};

/// Who a forwarded request comes from, as the machine that forwards it
/// vouches: each machine vouches for its own callers, a device's as the
/// device the gateway vouched for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Vouched {
    User,
    Device(crate::devices::VouchedDevice),
    Space(VouchedSpace),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VouchedSpace {
    pub space: SpaceId,
    /// Whether it reads every space, as one whose `read_any_space`
    /// permission is `direct` does.
    pub reads_every_space: bool,
    /// Whether it controls every space, as one whose `control_any_space`
    /// permission is `direct` does.
    pub controls_every_space: bool,
    /// Its effective permissions, as its machine computes them in its own
    /// repository, or for a chat without one in the global config.
    pub permissions: Permissions,
    /// Boxed, as it keeps [`Vouched`] small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granted: Option<Box<crate::approvals::Grant>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// Its space's priority, the most it gives the spaces below it.
    pub priority: crate::priority::Priority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::files::Attacher>,
    /// For a chat without a repository, whose permissions resolve in the
    /// repository each action is in: its tree's modes, which the owning
    /// machine resolves in the action's repository there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chat_modes: Vec<ChainedMode>,
}

/// The mode a space's agent started in, with the values its `--permission`
/// gave, in the chain of a chat without a repository from the top of its
/// tree down to it, each narrowed by the one above.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChainedMode {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    #[serde(default)]
    pub given: crate::config::permissions::PermissionsConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Forwarded {
    pub caller: Vouched,
    /// The request's method, as its caller sent it, which the owning
    /// machine reads as its own callers' requests.
    pub method: serde_json::Value,
    pub summary: String,
    /// The space it acts on, where its machine was chosen by one, which a
    /// request the hub holds follows should the hub take the space over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
    /// Whether its sender hears nothing of it should it expire, or fail,
    /// in the hub's queue, as for what only keeps another machine in step
    /// with this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unheard: bool,
}

impl Forwarded {
    /// The space it acts for: the space its machine was chosen by, else the
    /// one its method names by ID, else its caller's; none for the user's
    /// request that names none.
    pub fn acts_for(&self) -> Option<SpaceId> {
        let caller = match &self.caller {
            Vouched::Space(vouched) => Some(&vouched.space),
            Vouched::User | Vouched::Device(_) => None,
        };
        (self.space.clone())
            .or_else(|| self.named_space())
            .or_else(|| caller.cloned())
    }

    fn named_space(&self) -> Option<SpaceId> {
        match crate::protocol::Method::deserialize(&self.method).ok()? {
            crate::protocol::Method::Operation(operation) => operation.named_space().cloned(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Now,
    Queued,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Answered {
    pub frames: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Queued {
    pub machine: MemberId,
    pub name: String,
    pub last_seen: Option<UnixTime>,
    pub expires_at: UnixTime,
}

/// An event a space passes up the tree to a space on another machine. The
/// machine of `above` delivers it to the nearest space from `above` up with
/// an agent, passing it on where the tree goes on elsewhere. Without
/// `about`, it is a message for `above` itself, such as an approval request
/// routed to it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Told {
    pub above: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<ToldAbout>,
    pub for_user: bool,
    /// Whether it waits for the agent of `above` itself, which reads it once
    /// it starts, rather than going to the nearest space with an agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
    /// Whether it goes past that nearest space to the next party above:
    /// an agent's event in a space without an agent of its own comes from
    /// its coordinator, which acts there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub past_acting: bool,
    pub record: ToldRecord,
    /// Its delivery, which the receiving machine queues once however often
    /// it is sent: a sender that cannot tell whether it went sends it again
    /// under the same ID.
    pub delivery: DeliveryId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToldRecord {
    Alert {
        kind: AlertKind,
        message: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<SentFile>,
        /// Whether it starts its recipient's next turn, which its sender
        /// may decide otherwise than its kind does.
        wakes: bool,
    },
    Thread {
        kind: AlertKind,
        agent: String,
        user: String,
        /// What an agent that reads it in a workspace reads after `agent`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        workspace_note: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<SentFile>,
    },
}

impl Told {
    /// Shoal's message of `kind` for the space `space` itself, under a new
    /// delivery.
    pub fn message(space: SpaceId, kind: AlertKind, message: String) -> Self {
        Self {
            above: space,
            about: None,
            for_user: false,
            exact: false,
            past_acting: false,
            record: ToldRecord::Alert {
                kind,
                message,
                files: Vec::new(),
                wakes: kind.wakes(),
            },
            delivery: DeliveryId::generate(),
        }
    }
}

impl ToldRecord {
    pub fn kind(&self) -> AlertKind {
        match self {
            Self::Alert { kind, .. } | Self::Thread { kind, .. } => *kind,
        }
    }

    /// Whether it starts its recipient's next turn. A thread's post always
    /// wakes as its kind does.
    pub fn wakes(&self) -> bool {
        match self {
            Self::Alert { wakes, .. } => *wakes,
            Self::Thread { kind, .. } => kind.wakes(),
        }
    }

    pub fn texts(&self) -> (String, String) {
        match self {
            Self::Alert { message, .. } => (message.clone(), message.clone()),
            Self::Thread { agent, user, .. } => (agent.clone(), user.clone()),
        }
    }

    pub fn workspace_note(&self) -> &str {
        match self {
            Self::Alert { .. } => "",
            Self::Thread { workspace_note, .. } => workspace_note,
        }
    }

    pub fn files(&self) -> &[SentFile] {
        match self {
            Self::Alert { files, .. } | Self::Thread { files, .. } => files,
        }
    }
}

/// Where an event goes on from a machine whose tree ends below the
/// nearest party it reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Onward {
    pub above: SpaceId,
    /// Whether it still goes past the nearest party there, as
    /// [`Told::past_acting`] says.
    pub past_acting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToldAbout {
    pub space: SpaceId,
    pub name: SpaceName,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Expired {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<SpaceId>,
    pub machine: String,
    pub summary: String,
    pub queued_at: UnixTime,
    pub outcome: HeldOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeldOutcome {
    Expired,
    Unconfirmed,
    Refused { reason: String },
}

impl Queued {
    pub fn holding(&self, what: &str) -> String {
        let now = UnixTime::now();
        let seen = match self.last_seen {
            Some(seen) => format!("last seen {}", seen.local_ago(now)),
            None => "never connected".into(),
        };
        format!(
            "machine {} is offline ({seen}); the hub delivers {what} once it connects, unless it is still offline at {}",
            self.name,
            self.expires_at.local_minutes()
        )
    }
}

impl std::fmt::Display for Queued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.holding("this"))
    }
}

impl std::error::Error for Queued {}
