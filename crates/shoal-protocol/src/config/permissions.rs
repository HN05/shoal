//! `[permissions]` and `[modes.NAME.permissions]`: what a scoped agent may
//! do at once, after approval, or not at all. Values are ordered from the
//! narrowest to the widest: `deny` < `propose` < `gate` < `direct`.
use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::config::options::{Merge, Options};

states!(
    #[derive(PartialOrd, Ord)]
    /// Whether a scoped caller's action happens at once, waits for
    /// approval, or is refused.
    Opening: Variants {
        Deny => "deny",
        Propose => "propose",
        Gate => "gate",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    /// Whether a scoped caller's push happens at once, waits for approval,
    /// or is refused.
    Pushes: Variants {
        Deny => "deny",
        Propose => "propose",
        Gate => "gate",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    /// Whether a scoped caller may open an issue in another repository than
    /// its space's, at once or after approval.
    OtherRepositories: Variants {
        Deny => "deny",
        Propose => "propose",
        Gate => "gate",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    /// Whether a scoped caller takes an action at once, after approval, or
    /// not at all.
    Acting: Variants {
        Deny => "deny",
        Propose => "propose",
        Direct => "direct",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    /// Whether a scoped caller may take an action, which nothing asks
    /// approval for.
    Allowed: Variants {
        Deny => "deny",
        Direct => "direct",
    }
);

/// Every permission key, once: its field, its [`PermissionKey`] variant, the
/// name config gives it and its type of value. It defines
/// [`PermissionsConfig`], [`PermissionKey`] and [`Permissions`] and what
/// reads or narrows them key by key.
macro_rules! permission_keys {
    ($($(#[$doc:meta])* $field:ident: $key:ident => $name:literal, $value:ty;)+) => {
        /// What a scoped agent may do at once, after approval, or not at all, as
        /// one layer writes it; resolving the config fills what no layer sets.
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
            /// A permission, by the key config names it with.
            PermissionKey: Variants {
                $($key => $name,)+
            }
        );

        /// A space's effective permissions.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        pub struct Permissions {
            $(pub $field: Permission<$value>,)+
        }

        impl PermissionsConfig {
            /// The value this narrowing sets for `key`, as config names it.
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

            /// These permissions without the value they set for `key`.
            fn without(mut self, key: PermissionKey) -> Self {
                match key {
                    $(PermissionKey::$key => self.$field = None,)+
                }
                self
            }
        }

        impl PermissionKey {
            /// The values this permission takes, as config names them, from
            /// the narrowest.
            pub fn values(self) -> Vec<&'static str> {
                match self {
                    $(Self::$key => <$value>::ALL.iter().map(|value| value.as_str()).collect(),)+
                }
            }
        }

        impl Permissions {
            /// These permissions with each key `given` sets, as given.
            pub fn given(self, given: &PermissionsConfig) -> Self {
                Self {
                    $($field: self.$field.given(given.$field),)+
                }
            }

            /// These permissions of a space below one with `parent`, none wider
            /// than the parent's.
            pub fn below(self, parent: &Self) -> Self {
                Self {
                    $($field: self.$field.below(parent.$field),)+
                }
            }

            /// The value of each key.
            pub fn values(&self) -> PermissionsConfig {
                PermissionsConfig {
                    $($field: Some(self.$field.value),)+
                }
            }

            /// The value of `key`, as config names it, and where it comes from.
            pub fn get(&self, key: PermissionKey) -> (&'static str, PermissionSource) {
                match key {
                    $(PermissionKey::$key => (self.$field.value.as_str(), self.$field.from),)+
                }
            }

            /// The permissions `layered` gives, as a mode's.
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
    /// Opening an issue in another repository than the space's.
    issue_other_repositories: IssueOtherRepositories => "issue_other_repositories", OtherRepositories;
    /// Merging a PR or a branch with `shoal merge`, undoing a local merge
    /// and deleting a PR's branch.
    merge: Merge => "merge", Opening;
    /// Pushing to the workspace repository's remotes, with `shoal pr open`
    /// or plain `git push`.
    push: Push => "push", Pushes;
    /// Forge API requests through `shoal forge api` that are not reads.
    api_writes: ApiWrites => "api_writes", Acting;
    /// Installing, starting, stopping and restarting the daemon, and
    /// updating Shoal.
    daemon: Daemon => "daemon", Acting;
    /// Administering Shoal: its config, repositories, cleanup, the repair,
    /// adoption, restoring and moving of workspaces.
    admin: Admin => "admin", Acting;
    /// Starting agents, commands and jobs ahead of the queue, regardless of
    /// `max_heavy_agents` and memory.
    skip_queue: SkipQueue => "skip_queue", Acting;
    /// Removing or converting a space the user holds, and releasing the
    /// user's holds.
    user_holds: UserHolds => "user_holds", Acting;
    /// Reading, clearing and watching the user's notifications, the
    /// daemon-wide problems the inbox lists, and Shoal's own log.
    notifications: Notifications => "notifications", Allowed;
    /// Deciding, as the user would, any approval request of a space below.
    decide: Decide => "decide", Allowed;
    /// Approving CI runs that wait for approval.
    ci_approve: CiApprove => "ci_approve", Acting;
    /// Approving and requesting changes on PRs.
    pr_review: PrReview => "pr_review", Acting;
    /// Pausing, resuming and running triggers.
    triggers: Triggers => "triggers", Acting;
    /// Reading spaces outside the space's own subtree as those below it.
    read_any_space: ReadAnySpace => "read_any_space", Acting;
    /// Acting on spaces outside the space's own subtree as on those below
    /// it.
    control_any_space: ControlAnySpace => "control_any_space", Acting;
}

/// Refuse `value` of `key` where it is wider than `held`.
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
    /// Each key's value where no mode or config sets one.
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
        user_holds: Some(Acting::Propose),
        notifications: Some(Allowed::Deny),
        decide: Some(Allowed::Deny),
        ci_approve: Some(Acting::Propose),
        pr_review: Some(Acting::Propose),
        triggers: Some(Acting::Propose),
        read_any_space: Some(Acting::Direct),
        control_any_space: Some(Acting::Deny),
    };

    /// The defaults of a mode that coordinates rather than edits: it opens
    /// and decides its children's issues elsewhere.
    pub const COORDINATING: Self = Self {
        issue_other_repositories: Some(OtherRepositories::Direct),
        ..Self::KEY_DEFAULTS
    };

    /// The defaults of a reviewer, which only reads and writes its review:
    /// it neither pushes nor opens or merges issues and PRs.
    pub const REVIEWING: Self = Self {
        issue_open: Some(Opening::Deny),
        pr_open: Some(Opening::Deny),
        issue_other_repositories: Some(OtherRepositories::Deny),
        merge: Some(Opening::Deny),
        push: Some(Pushes::Deny),
        ..Self::KEY_DEFAULTS
    };

    /// The defaults of an auditor, which only reads the code and opens
    /// issues: it neither pushes nor opens or merges PRs.
    pub const AUDITING: Self = Self {
        pr_open: Some(Opening::Deny),
        merge: Some(Opening::Deny),
        push: Some(Pushes::Deny),
        ..Self::KEY_DEFAULTS
    };

    /// The defaults of a mode that orchestrates, which reaches every space
    /// and does what the user would, but proposes what stops every agent.
    pub const ORCHESTRATING: Self = Self {
        merge: Some(Opening::Direct),
        api_writes: Some(Acting::Propose),
        daemon: Some(Acting::Propose),
        admin: Some(Acting::Direct),
        skip_queue: Some(Acting::Direct),
        user_holds: Some(Acting::Direct),
        notifications: Some(Allowed::Direct),
        decide: Some(Allowed::Direct),
        ci_approve: Some(Acting::Direct),
        pr_review: Some(Acting::Direct),
        control_any_space: Some(Acting::Direct),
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
        user_holds: Some(Acting::Direct),
        notifications: Some(Allowed::Direct),
        decide: Some(Allowed::Direct),
        ci_approve: Some(Acting::Direct),
        pr_review: Some(Acting::Direct),
        triggers: Some(Acting::Direct),
        read_any_space: Some(Acting::Direct),
        control_any_space: Some(Acting::Direct),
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
        user_holds: Some(Acting::Deny),
        notifications: Some(Allowed::Deny),
        decide: Some(Allowed::Deny),
        ci_approve: Some(Acting::Deny),
        pr_review: Some(Acting::Deny),
        triggers: Some(Acting::Deny),
        read_any_space: Some(Acting::Deny),
        control_any_space: Some(Acting::Deny),
    };

    /// The permissions of the built-in space mode `mode`, which neither
    /// config nor a space above changes; none for any other mode.
    pub fn of_built_in_mode(mode: &super::modes::ModeName) -> Option<Self> {
        use super::modes::ModeName;
        [
            (ModeName::ROOT, Self::ROOT),
            (ModeName::SYSTEM, Self::SYSTEM),
        ]
        .into_iter()
        .find_map(|(name, permissions)| (name == *mode).then_some(permissions))
    }

    /// The narrowing that `--permission KEY=VALUE` `assignments` give. A
    /// later assignment of a key replaces an earlier one.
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

    /// Whether the narrowing sets no key.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The `--permission KEY=VALUE` assignments that give this narrowing.
    pub fn assignments(&self) -> Vec<String> {
        (PermissionKey::ALL.iter())
            .filter_map(|&key| Some(format!("{key}={}", self.get(key)?)))
            .collect()
    }

    /// One change per key this narrowing sets, each setting that key alone,
    /// as one `--permission KEY=VALUE` gives it.
    pub fn changes(&self) -> Vec<PermissionChange> {
        (PermissionKey::ALL.iter())
            .filter(|&&key| self.get(key).is_some())
            .map(|&key| PermissionChange {
                set: self.only(&[key]),
                dropped: Vec::new(),
            })
            .collect()
    }

    /// These permissions with only the values they set for `keys`.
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
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.dropped.is_empty()
    }

    /// The change `--permission KEY=VALUE` makes, where `mode` as the value
    /// drops the key's given value; refusing an unknown key or value.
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

    /// The values `--permission KEY=VALUE` takes for `key`: its permission's,
    /// then `mode`.
    pub fn values(key: PermissionKey) -> Vec<&'static str> {
        let mut values = key.values();
        values.push(MODE_VALUE);
        values
    }

    /// The `--permission KEY=VALUE` assignments that make this change,
    /// `KEY=mode` for each key it drops.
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

    /// One change of `changes`, a later one of a key replacing an earlier
    /// one.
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

    /// `later` made after `earlier`, either of which may change nothing: a
    /// key both set takes `later`'s value.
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

    /// The permissions `given`, an agent was given, after this change.
    pub fn applied_to(&self, given: PermissionsConfig) -> PermissionsConfig {
        let mut applied = (self.dropped.iter()).fold(given, |given, &key| given.without(key));
        applied.merge(self.set, Merge::SameLevel);
        applied
    }
}

/// The value `--permission KEY=mode` gives to drop a key's given value.
pub const MODE_VALUE: &str = "mode";

states!(
    /// Where a space's permission comes from.
    PermissionSource {
        /// Its agent's mode, with `[permissions]` and the key's default.
        Mode => "mode",
        /// The `--permission` given to its agent when it started, resumed or
        /// restarted.
        Given => "given",
        /// The space above it, whose permission is narrower.
        Parent => "parent",
    }
);

/// One effective permission and where it comes from.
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

    /// This permission set to `value`, where a `--permission` given to the
    /// agent sets one, whatever its mode and the space above allow.
    fn given(self, value: Option<T>) -> Self {
        match value {
            Some(value) => Self {
                value,
                from: PermissionSource::Given,
            },
            None => self,
        }
    }

    /// This permission of a space below one with `parent`: the parent's
    /// where it is narrower.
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
    /// The permission `key` as a refusal cites it, with where it comes from.
    pub fn cited(&self, key: &str) -> String {
        cite(key, &self.value, self.from)
    }
}

impl Permission<Opening> {
    /// How the action `key` governs happens, refusing it as `action`, such
    /// as "open PRs", where the permission is `deny`.
    pub fn opening(self, key: PermissionKey, action: &str) -> Result<Opening> {
        if self.value == Opening::Deny {
            bail!("agents here cannot {action}: {}", self.cited(key.as_str()));
        }
        Ok(self.value)
    }
}

/// The permission `key` with `value` from `from`, as a refusal cites it.
fn cite(key: &str, value: &dyn std::fmt::Display, from: PermissionSource) -> String {
    let from = match from {
        PermissionSource::Mode => "its agent's mode",
        PermissionSource::Given => "the --permission given to its agent",
        PermissionSource::Parent => "the space above it",
    };
    format!("the space's {key} permission is \"{value}\", from {from}")
}

impl Permissions {
    /// Each key with its value and where it comes from, in config order.
    pub fn entries(&self) -> impl Iterator<Item = (PermissionKey, &'static str, PermissionSource)> {
        (PermissionKey::ALL.iter()).map(|&key| {
            let (value, from) = self.get(key);
            (key, value, from)
        })
    }

    /// The first of `keys` these permissions hold below `direct`, cited;
    /// none when every one is `direct`.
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

    /// The permission `key` as a refusal cites it, with where it comes from.
    pub fn cited(&self, key: PermissionKey) -> String {
        let (value, from) = self.get(key);
        cite(key.as_str(), &value, from)
    }
}

#[cfg(test)]
mod tests;
