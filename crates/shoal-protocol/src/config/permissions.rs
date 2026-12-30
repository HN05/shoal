//! Permission values are ordered from the narrowest to the widest: `deny` <
//! `propose` < `gate` < `direct`.
use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::config::options::{Merge, Options};

states!(
    #[derive(PartialOrd, Ord)]
    Opening: Variants {
        Deny => "deny",
        Propose => "propose",
        Gate => "gate",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    Pushes: Variants {
        Deny => "deny",
        Propose => "propose",
        Gate => "gate",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    OtherRepositories: Variants {
        Deny => "deny",
        Propose => "propose",
        Gate => "gate",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    ToolCalls: Variants {
        Deny => "deny",
        Propose => "propose",
        Gate => "gate",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    Acting: Variants {
        Deny => "deny",
        Propose => "propose",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    Allowed: Variants {
        Deny => "deny",
        Direct => "direct",
    }
);

macro_rules! permission_keys {
    ($($(#[$doc:meta])* $field:ident: $key:ident => $name:literal, $value:ty;)+) => {
        #[derive(
            Debug,
            Default,
            Clone,
            Copy,
            PartialEq,
            Eq,
            Serialize,
            Deserialize,
            Options,
            JsonSchema,
        )]
        #[serde(default, deny_unknown_fields)]
        #[options(resolved = Self)]
        pub struct PermissionsConfig {
            $(
                $(#[$doc])*
                #[serde(skip_serializing_if = "Option::is_none")]
                pub $field: Option<$value>,
            )+
        }

        states!(
            PermissionKey: Variants {
                $($key => $name,)+
            }
        );

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        pub struct Permissions {
            $(pub $field: Permission<$value>,)+
        }

        impl PermissionsConfig {
            pub fn get(&self, key: PermissionKey) -> Option<&'static str> {
                match key {
                    $(PermissionKey::$key => self.$field.map(<$value>::as_str),)+
                }
            }

            /// Refuse a key these permissions set wider than the giver's own
            /// permission for it, `held`, since a scoped caller gives only what it
            /// holds itself.
            pub fn ensure_held(&self, held: &Permissions) -> Result<()> {
                $(within(PermissionKey::$key, self.$field, held.$field)?;)+
                Ok(())
            }

            fn without(mut self, key: PermissionKey) -> Self {
                match key {
                    $(PermissionKey::$key => self.$field = None,)+
                }
                self
            }
        }

        impl PermissionKey {
            pub fn values(self) -> Vec<&'static str> {
                match self {
                    $(Self::$key => <$value>::ALL.iter().map(|value| value.as_str()).collect(),)+
                }
            }
        }

        impl Permissions {
            pub fn given(self, given: &PermissionsConfig) -> Self {
                Self {
                    $($field: self.$field.given(given.$field),)+
                }
            }

            pub fn below(self, parent: &Self) -> Self {
                Self {
                    $($field: self.$field.below(parent.$field),)+
                }
            }

            /// Each key set wider here than both `current` and `held` have it,
            /// with its value here.
            pub fn raised_over(
                &self,
                current: &Self,
                held: &Self,
            ) -> Vec<(PermissionKey, &'static str)> {
                let mut raised = Vec::new();
                $(if self.$field.value > current.$field.value.max(held.$field.value) {
                    raised.push((PermissionKey::$key, self.$field.value.as_str()));
                })+
                raised
            }

            pub fn values(&self) -> PermissionsConfig {
                PermissionsConfig {
                    $($field: Some(self.$field.value),)+
                }
            }

            pub fn get(&self, key: PermissionKey) -> (&'static str, PermissionSource) {
                match key {
                    $(PermissionKey::$key => (self.$field.value.as_str(), self.$field.from),)+
                }
            }

            pub fn of_mode(layered: PermissionsConfig) -> Self {
                Self {
                    $($field: Permission::of_mode(layered.$field),)+
                }
            }
        }
    };
}

permission_keys! {
    issue_open: IssueOpen => "issue_open", Opening;
    pr_open: PrOpen => "pr_open", Opening;
    issue_other_repositories: IssueOtherRepositories => "issue_other_repositories", OtherRepositories;
    merge: Merge => "merge", Opening;
    push: Push => "push", Pushes;
    api_writes: ApiWrites => "api_writes", Acting;
    daemon: Daemon => "daemon", Acting;
    admin: Admin => "admin", Acting;
    skip_queue: SkipQueue => "skip_queue", Acting;
    notifications: Notifications => "notifications", Allowed;
    decide: Decide => "decide", Allowed;
    ci_approve: CiApprove => "ci_approve", Acting;
    pr_review: PrReview => "pr_review", Acting;
    triggers: Triggers => "triggers", Acting;
    skills: Skills => "skills", Acting;
    labels: Labels => "labels", Acting;
    read_any_space: ReadAnySpace => "read_any_space", Acting;
    control_any_space: ControlAnySpace => "control_any_space", Acting;
    agent_tool_calls: AgentToolCalls => "agent_tool_calls", ToolCalls;
    read_store: ReadStore => "read_store", Acting;
}

fn within<T: Ord + Copy + std::fmt::Display>(
    key: PermissionKey,
    value: Option<T>,
    held: Permission<T>,
) -> Result<()> {
    match value {
        Some(value) if value > held.value => bail!(
            "--permission {key}={value} gives more than the giver holds: {}; a space gives only what it holds",
            held.cited(key.as_str())
        ),
        _ => Ok(()),
    }
}

impl PermissionsConfig {
    pub const KEY_DEFAULTS: Self = Self {
        issue_open: Some(Opening::Direct),
        pr_open: Some(Opening::Direct),
        issue_other_repositories: Some(OtherRepositories::Propose),
        merge: Some(Opening::Propose),
        push: Some(Pushes::Direct),
        api_writes: Some(Acting::Deny),
        daemon: Some(Acting::Deny),
        admin: Some(Acting::Propose),
        skip_queue: Some(Acting::Propose),
        notifications: Some(Allowed::Deny),
        decide: Some(Allowed::Deny),
        ci_approve: Some(Acting::Propose),
        pr_review: Some(Acting::Propose),
        triggers: Some(Acting::Propose),
        skills: Some(Acting::Propose),
        labels: Some(Acting::Propose),
        read_any_space: Some(Acting::Direct),
        control_any_space: Some(Acting::Deny),
        agent_tool_calls: Some(ToolCalls::Direct),
        read_store: Some(Acting::Direct),
    };

    pub const COORDINATING: Self = Self {
        issue_other_repositories: Some(OtherRepositories::Direct),
        ..Self::KEY_DEFAULTS
    };

    pub const CONFIGURING: Self = Self {
        admin: Some(Acting::Direct),
        ..Self::COORDINATING
    };

    pub const REVIEWING: Self = Self {
        issue_open: Some(Opening::Deny),
        pr_open: Some(Opening::Deny),
        issue_other_repositories: Some(OtherRepositories::Deny),
        merge: Some(Opening::Deny),
        push: Some(Pushes::Deny),
        ..Self::KEY_DEFAULTS
    };

    pub const AUDITING: Self = Self {
        pr_open: Some(Opening::Deny),
        merge: Some(Opening::Deny),
        push: Some(Pushes::Deny),
        ..Self::KEY_DEFAULTS
    };

    pub const ORCHESTRATING: Self = Self {
        merge: Some(Opening::Direct),
        api_writes: Some(Acting::Propose),
        daemon: Some(Acting::Propose),
        admin: Some(Acting::Direct),
        skip_queue: Some(Acting::Direct),
        notifications: Some(Allowed::Direct),
        decide: Some(Allowed::Direct),
        ci_approve: Some(Acting::Direct),
        pr_review: Some(Acting::Direct),
        control_any_space: Some(Acting::Direct),
        labels: Some(Acting::Direct),
        ..Self::COORDINATING
    };

    /// The permissions of the `root` mode, space 0's: every key at its
    /// widest, so that every request has a party that can decide it.
    pub const ROOT: Self = Self {
        issue_open: Some(Opening::Direct),
        pr_open: Some(Opening::Direct),
        issue_other_repositories: Some(OtherRepositories::Direct),
        merge: Some(Opening::Direct),
        push: Some(Pushes::Direct),
        api_writes: Some(Acting::Direct),
        daemon: Some(Acting::Direct),
        admin: Some(Acting::Direct),
        skip_queue: Some(Acting::Direct),
        notifications: Some(Allowed::Direct),
        decide: Some(Allowed::Direct),
        ci_approve: Some(Acting::Direct),
        pr_review: Some(Acting::Direct),
        triggers: Some(Acting::Direct),
        skills: Some(Acting::Direct),
        labels: Some(Acting::Direct),
        read_any_space: Some(Acting::Direct),
        control_any_space: Some(Acting::Direct),
        agent_tool_calls: Some(ToolCalls::Direct),
        read_store: Some(Acting::Direct),
    };

    /// The permissions of the `system` mode, the system space's: every key
    /// at its narrowest, so that no process below it acts beyond its own
    /// space.
    pub const SYSTEM: Self = Self {
        issue_open: Some(Opening::Deny),
        pr_open: Some(Opening::Deny),
        issue_other_repositories: Some(OtherRepositories::Deny),
        merge: Some(Opening::Deny),
        push: Some(Pushes::Deny),
        api_writes: Some(Acting::Deny),
        daemon: Some(Acting::Deny),
        admin: Some(Acting::Deny),
        skip_queue: Some(Acting::Deny),
        notifications: Some(Allowed::Deny),
        decide: Some(Allowed::Deny),
        ci_approve: Some(Acting::Deny),
        pr_review: Some(Acting::Deny),
        triggers: Some(Acting::Deny),
        skills: Some(Acting::Deny),
        labels: Some(Acting::Deny),
        read_any_space: Some(Acting::Deny),
        control_any_space: Some(Acting::Deny),
        agent_tool_calls: Some(ToolCalls::Deny),
        read_store: Some(Acting::Deny),
    };

    pub fn of_built_in_mode(mode: &super::modes::ModeName) -> Option<Self> {
        use super::modes::ModeName;
        [
            (ModeName::ROOT, Self::ROOT),
            (ModeName::SYSTEM, Self::SYSTEM),
        ]
        .into_iter()
        .find_map(|(name, permissions)| (name == *mode).then_some(permissions))
    }

    pub fn assigned(assignments: &[String]) -> Result<Self> {
        let mut narrowing = Self::default();
        for assignment in assignments {
            let (key, value) = (assignment.split_once('='))
                .with_context(|| format!("--permission {assignment}: give KEY=VALUE"))?;
            let one: Self = toml::from_str(&format!("{} = {:?}", key.trim(), value.trim()))
                .with_context(|| format!("--permission {assignment}"))?;
            narrowing.merge(one, Merge::SameLevel);
        }
        Ok(narrowing)
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn assignments(&self) -> Vec<String> {
        (PermissionKey::ALL.iter())
            .filter_map(|&key| Some(format!("{key}={}", self.get(key)?)))
            .collect()
    }

    pub fn changes(&self) -> Vec<PermissionChange> {
        (PermissionKey::ALL.iter())
            .filter(|&&key| self.get(key).is_some())
            .map(|&key| PermissionChange {
                set: self.only(&[key]),
                dropped: Vec::new(),
            })
            .collect()
    }

    fn only(self, keys: &[PermissionKey]) -> Self {
        (PermissionKey::ALL.iter())
            .filter(|key| !keys.contains(key))
            .fold(self, |only, &key| only.without(key))
    }
}

/// What `--permission` assignments change in the permissions an agent was
/// given: each key `set` names takes its value, each `KEY=mode` in `dropped`
/// loses the one it was given, and the rest keep theirs.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PermissionChange {
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    pub set: PermissionsConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<PermissionKey>,
}

impl PermissionChange {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.dropped.is_empty()
    }

    pub fn assigned(assignment: &str) -> Result<Self> {
        match assignment.split_once('=') {
            Some((key, value)) if value.trim() == MODE_VALUE => {
                let key = (PermissionKey::ALL.iter())
                    .find(|known| known.as_str() == key.trim())
                    .with_context(|| format!("--permission {assignment}: unknown key"))?;
                Ok(Self {
                    set: PermissionsConfig::default(),
                    dropped: vec![*key],
                })
            }
            _ => Ok(Self {
                set: PermissionsConfig::assigned(&[assignment.to_owned()])?,
                dropped: Vec::new(),
            }),
        }
    }

    pub fn values(key: PermissionKey) -> Vec<&'static str> {
        let mut values = key.values();
        values.push(MODE_VALUE);
        values
    }

    pub fn assignments(&self) -> Vec<String> {
        let dropped = (self.dropped.iter()).map(|key| format!("{key}={MODE_VALUE}"));
        self.set.assignments().into_iter().chain(dropped).collect()
    }

    /// The change that turns the permissions `recorded` gives into those
    /// `given` gives, which a registration or restore brings in rather than
    /// keeps: each key `given` sets to another value, and each `recorded`
    /// sets that `given` drops.
    pub fn between(recorded: &PermissionsConfig, given: &PermissionsConfig) -> Self {
        let keys = PermissionKey::ALL.iter().copied();
        let changed = keys.filter(|&key| given.get(key) != recorded.get(key));
        let (set, dropped): (Vec<_>, Vec<_>) = changed.partition(|&key| given.get(key).is_some());
        Self {
            set: given.only(&set),
            dropped,
        }
    }

    pub fn combined(changes: &[Self]) -> Self {
        let mut combined = Self::default();
        for change in changes {
            for &key in &change.dropped {
                combined.set = combined.set.without(key);
                if !combined.dropped.contains(&key) {
                    combined.dropped.push(key);
                }
            }
            combined
                .dropped
                .retain(|&key| change.set.get(key).is_none());
            combined.set.merge(change.set, Merge::SameLevel);
        }
        combined
    }

    pub fn then(earlier: Option<Self>, later: Option<Self>) -> Option<Self> {
        let changes: Vec<Self> = earlier.into_iter().chain(later).collect();
        (!changes.is_empty()).then(|| Self::combined(&changes))
    }

    /// Whether checking it against `held` needs the fallback of a key it
    /// drops: one that `held` does not hold at its widest, which a wider
    /// fallback could pass.
    pub fn needs_fallback(&self, held: &Permissions) -> bool {
        (self.dropped.iter()).any(|&key| {
            PermissionsConfig::ROOT
                .only(&[key])
                .ensure_held(held)
                .is_err()
        })
    }

    /// Refuse a key this change sets wider than `held`, a scoped giver's
    /// own permissions, or drops to a wider value of `fallback`, those the
    /// agent has without what it was given.
    pub fn ensure_held(&self, fallback: &Permissions, held: &Permissions) -> Result<()> {
        self.set.ensure_held(held)?;
        for &key in &self.dropped {
            if fallback.values().only(&[key]).ensure_held(held).is_err() {
                let ((value, _), (holds, from)) = (fallback.get(key), held.get(key));
                bail!(
                    "--permission {key}={MODE_VALUE} would give {key}={value}, which the giver does not hold: {}; a space gives only what it holds",
                    cite(key.as_str(), &holds, from)
                );
            }
        }
        Ok(())
    }

    pub fn applied_to(&self, given: PermissionsConfig) -> PermissionsConfig {
        let mut applied = (self.dropped.iter()).fold(given, |given, &key| given.without(key));
        applied.merge(self.set, Merge::SameLevel);
        applied
    }
}

pub const MODE_VALUE: &str = "mode";

states!(
    PermissionSource {
        Mode => "mode",
        Given => "given",
        Parent => "parent",
    }
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Permission<T> {
    pub value: T,
    pub from: PermissionSource,
}

impl<T: Ord + Copy> Permission<T> {
    fn of_mode(value: Option<T>) -> Self {
        Self {
            value: value.expect("every key has a default"),
            from: PermissionSource::Mode,
        }
    }

    fn given(self, value: Option<T>) -> Self {
        match value {
            Some(value) => Self {
                value,
                from: PermissionSource::Given,
            },
            None => self,
        }
    }

    fn below(self, parent: Self) -> Self {
        match parent.value < self.value {
            true => Self {
                value: parent.value,
                from: PermissionSource::Parent,
            },
            false => self,
        }
    }
}

impl<T: std::fmt::Display> Permission<T> {
    pub fn cited(&self, key: &str) -> String {
        cite(key, &self.value, self.from)
    }
}

impl Permission<Opening> {
    pub fn opening(self, key: PermissionKey, action: &str) -> Result<Opening> {
        if self.value == Opening::Deny {
            bail!("agents here cannot {action}: {}", self.cited(key.as_str()));
        }
        Ok(self.value)
    }
}

fn cite(key: &str, value: &dyn std::fmt::Display, from: PermissionSource) -> String {
    let from = match from {
        PermissionSource::Mode => "its agent's mode",
        PermissionSource::Given => "the --permission given to its agent",
        PermissionSource::Parent => "the space above it",
    };
    format!("the space's {key} permission is \"{value}\", from {from}")
}

impl Permissions {
    pub fn entries(&self) -> impl Iterator<Item = (PermissionKey, &'static str, PermissionSource)> {
        (PermissionKey::ALL.iter()).map(|&key| {
            let (value, from) = self.get(key);
            (key, value, from)
        })
    }

    pub fn withheld(&self, keys: &[PermissionKey]) -> Option<String> {
        (keys.iter())
            .find(|&&key| self.acting(key) != Acting::Direct)
            .map(|&key| self.cited(key))
    }

    /// What `key` lets the space do, whichever of its values the key takes:
    /// `gate` asks for approval as `propose` does, of the gate first.
    pub fn acting(&self, key: PermissionKey) -> Acting {
        match self.level(key) {
            Pushes::Deny => Acting::Deny,
            Pushes::Propose | Pushes::Gate => Acting::Propose,
            Pushes::Direct => Acting::Direct,
        }
    }

    /// Whether the gate decides an action `keys` govern: the narrowest of
    /// their values is `gate`. One `propose` among them asks the user.
    pub fn gated(&self, keys: &[PermissionKey]) -> bool {
        let narrowest = keys.iter().map(|&key| self.level(key)).min();
        narrowest == Some(Pushes::Gate)
    }

    /// The value of `key` on the scale every key's values share, which
    /// `push`'s values span.
    fn level(&self, key: PermissionKey) -> Pushes {
        let (value, _) = self.get(key);
        (Pushes::ALL.iter().copied())
            .find(|level| level.as_str() == value)
            .expect("every value is deny, propose, gate or direct")
    }

    pub fn cited(&self, key: PermissionKey) -> String {
        let (value, from) = self.get(key);
        cite(key.as_str(), &value, from)
    }
}

#[cfg(test)]
mod tests;
