use std::collections::BTreeMap;

mod files;
pub use files::Files;
pub(crate) use files::{fill, fill_recovering, template_files};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use shoal_protocol::placement::snapshot as placement;

use crate::config::{options::Options, permissions::PermissionsConfig, repo::RepoConfig};

pub use shoal_protocol::config::modes::{
    BuildOutputs, ModeName, ModeShape, ModeShapes, ModeWorktree,
};
pub use shoal_protocol::placement::snapshot::Weight;

pub const REVIEW_RULE: &str = "review";
const WORK_RULE: &str = "work";

const WORKER_IDLE_WAKE_MINUTES: u64 = 60;
const MAX_IDLE_WAKE_MINUTES: u64 = 365 * 24 * 60;

pub(super) const MODES_DIR: &str = "modes";
pub(super) const RULES_DIR: &str = "rules";

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Mode)]
pub struct ModeConfig {
    #[option(resolve = worktree_or_repository -> ModeWorktree)]
    pub worktree: Option<ModeWorktree>,
    #[option(default = false)]
    pub implements: Option<bool>,
    /// False opens a new workspace at a commit, without a branch or setup.
    #[option(default = true)]
    pub(crate) branch: Option<bool>,
    /// Only a mode without a worktree may have none.
    #[option(default = true)]
    pub(crate) repository: Option<bool>,
    /// False: its agents only read the code, so its new worktrees take no
    /// build outputs.
    #[option(default = true)]
    pub(crate) builds: Option<bool>,
    #[option(list)]
    pub(crate) rules: Vec<String>,
    #[option(template, default = String::new())]
    pub(crate) instructions: Option<String>,
    pub(crate) focus: Option<bool>,
    #[option(default = 0)]
    pub(crate) idle_wake_minutes: Option<u64>,
    #[option(section)]
    pub(crate) permissions: PermissionsConfig,
    #[option(section)]
    pub(crate) agents: crate::agent_tiers::ModeAgents,
    #[option(default = Weight::Heavy)]
    pub weight: Option<Weight>,
    pub label: Option<String>,
}

impl ModeConfig {
    /// Whether the layer sets nothing of the mode besides its agents.
    fn sets_only_agents(&self) -> bool {
        let Self {
            worktree,
            implements,
            branch,
            repository,
            builds,
            rules,
            instructions,
            focus,
            idle_wake_minutes,
            permissions,
            agents: _,
            weight,
            label,
        } = self;
        let flags = [implements, branch, repository, builds, focus];
        flags.into_iter().all(Option::is_none)
            && worktree.is_none()
            && rules.is_empty()
            && instructions.is_none()
            && idle_wake_minutes.is_none()
            && permissions.is_empty()
            && weight.is_none()
            && label.is_none()
    }
}

/// The agent of a mode no layer gives a `worktree` adds one exactly when the
/// mode has a repository.
fn worktree_or_repository(
    worktree: Option<ModeWorktree>,
    mode: &ModeConfig,
) -> Result<ModeWorktree> {
    Ok(worktree.unwrap_or(match mode.repository {
        Some(false) => ModeWorktree::None,
        Some(true) | None => ModeWorktree::ByAgent,
    }))
}

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Rule)]
pub struct RuleConfig {
    #[option(template, default = String::new())]
    pub text: Option<String>,
}

/// The modes Shoal ships, each with a rule of its own name last, which a
/// repository's `rules/<mode>.md` extends, and all but the reviewer with the
/// `work` rule first; the modes that wait for the user's input take the
/// terminal, only the worker is woken while it stays idle, and the modes
/// that only read code take no build outputs.
pub fn built_in_modes() -> BTreeMap<String, ModeConfig> {
    let mode = |name: &ModeName,
                worktree: ModeWorktree,
                shared: &[ModeName],
                instructions: &str| ModeConfig {
        worktree: Some(worktree),
        implements: (name == &ModeName::DEFAULT || name == &ModeName::COORDINATE).then_some(true),
        branch: None,
        repository: None,
        builds: None,
        rules: std::iter::once(WORK_RULE)
            .chain(shared.iter().chain([name]).map(ModeName::as_str))
            .map(str::to_owned)
            .collect(),
        instructions: Some(instructions.to_owned()),
        focus: None,
        idle_wake_minutes: None,
        permissions: PermissionsConfig::default(),
        agents: Default::default(),
        // The chats wait for the user, not for the machine, also when a
        // layer has them open a worktree.
        weight: Some(match worktree.works_in_one() {
            false => Weight::Light,
            true => Weight::Heavy,
        }),
        label: None,
    };
    let focused = |mode: ModeConfig| ModeConfig {
        focus: Some(true),
        ..mode
    };
    let chat = [ModeName::CHAT];
    BTreeMap::from([
        (
            ModeName::DEFAULT.into(),
            ModeConfig {
                idle_wake_minutes: Some(WORKER_IDLE_WAKE_MINUTES),
                ..mode(
                    &ModeName::DEFAULT,
                    ModeWorktree::ByAgent,
                    &[],
                    include_str!("modes/worker.md"),
                )
            },
        ),
        (
            ModeName::CHAT.into(),
            focused(mode(&ModeName::CHAT, ModeWorktree::None, &[], "")),
        ),
        (
            ModeName::PLAN.into(),
            ModeConfig {
                builds: Some(false),
                ..focused(mode(
                    &ModeName::PLAN,
                    ModeWorktree::None,
                    &chat,
                    include_str!("modes/plan.md"),
                ))
            },
        ),
        (
            ModeName::COORDINATE.into(),
            mode(
                &ModeName::COORDINATE,
                ModeWorktree::None,
                &chat,
                include_str!("modes/coordinate.md"),
            ),
        ),
        (
            ModeName::ORCHESTRATE.into(),
            ModeConfig {
                repository: Some(false),
                ..focused(mode(&ModeName::ORCHESTRATE, ModeWorktree::None, &chat, ""))
            },
        ),
        (
            ModeName::CONFIGURE.into(),
            ModeConfig {
                repository: Some(false),
                ..focused(mode(&ModeName::CONFIGURE, ModeWorktree::None, &chat, ""))
            },
        ),
        (ModeName::REVIEW.into(), review_mode()),
        (
            ModeName::AUDIT.into(),
            ModeConfig {
                branch: Some(false),
                builds: Some(false),
                weight: Some(Weight::Light),
                ..mode(&ModeName::AUDIT, ModeWorktree::AtStart, &[], "")
            },
        ),
    ])
}

/// The reviewer's mode: a light agent in a workspace at the commit it
/// reviews, told how to write a review, whose style the `review` rule
/// gives, from another family than the agent whose work it reviews. Shoal's
/// review requests rely on its shape, so layers change only its agents.
fn review_mode() -> ModeConfig {
    ModeConfig {
        worktree: Some(ModeWorktree::AtStart),
        implements: None,
        branch: None,
        repository: None,
        builds: Some(false),
        rules: vec![REVIEW_RULE.to_owned()],
        instructions: Some(include_str!("modes/review.md").to_owned()),
        focus: None,
        idle_wake_minutes: None,
        permissions: PermissionsConfig::default(),
        agents: crate::agent_tiers::ModeAgents {
            avoid_parent_family: Some(true),
            ..Default::default()
        },
        weight: Some(Weight::Light),
        label: None,
    }
}

/// The rules Shoal ships; the rules named after the modes that have no text
/// of their own are empty, for a repository to extend.
pub(crate) fn built_in_rules() -> BTreeMap<String, RuleConfig> {
    let rule = |text: &str| RuleConfig {
        text: Some(text.to_owned()),
    };
    let empty = [
        ModeName::DEFAULT,
        ModeName::CHAT,
        ModeName::PLAN,
        ModeName::COORDINATE,
    ]
    .map(|name| (name.as_str().to_owned(), rule("")));
    BTreeMap::from([
        (WORK_RULE.to_owned(), rule(include_str!("rules/work.md"))),
        (
            REVIEW_RULE.to_owned(),
            rule(include_str!("rules/review.md")),
        ),
        (
            ModeName::ORCHESTRATE.as_str().to_owned(),
            rule(include_str!("rules/orchestrate.md")),
        ),
        (
            ModeName::AUDIT.as_str().to_owned(),
            rule(include_str!("rules/audit.md")),
        ),
        (
            ModeName::CONFIGURE.as_str().to_owned(),
            rule(include_str!("rules/configure.md")),
        ),
    ])
    .into_iter()
    .chain(empty)
    .collect()
}

/// The mode and rule names one layer writes, which name their files, and
/// the default mode's worktree, which its agents always work in.
pub(crate) fn validate(config: &RepoConfig) -> Result<()> {
    for (name, mode) in &config.modes {
        crate::config_error::at(&["modes", name], crate::validate::name("mode", name))?;
        let changes = match mode.sets_only_agents() {
            true => ModeChange::Agents,
            false => ModeChange::Mode,
        };
        crate::config_error::at(
            &["modes", name],
            ensure_configurable(&name.as_str().into(), changes),
        )?;
        crate::config_error::at(
            &["modes", name, "instructions"],
            crate::placeholders::refuse_renamed(
                format_args!("modes.{name}.instructions"),
                mode.instructions.as_deref().unwrap_or_default(),
            ),
        )?;
        if let Some(ranking) = &mode.agents.ranking {
            crate::config_error::at(&["modes", name, "agents", "ranking"], ranking.validate())?;
        }
        crate::config_error::ensure(
            &format!("modes.{name}.idle_wake_minutes"),
            mode.idle_wake_minutes
                .is_none_or(|minutes| minutes <= MAX_IDLE_WAKE_MINUTES),
            format_args!("modes.{name}.idle_wake_minutes must be at most {MAX_IDLE_WAKE_MINUTES}"),
        )?;
    }
    let default = ModeName::DEFAULT;
    let default_mode = config.modes.get(default.as_str());
    crate::config_error::ensure(
        &format!("modes.{default}.worktree"),
        default_mode
            .and_then(|mode| mode.worktree)
            .is_none_or(ModeWorktree::works_in_one),
        format_args!(
            "modes.{default}.worktree must be true or \"agent\": the agents shoal start \
         launches without --mode work in a worktree; define another mode for spaces without one"
        ),
    )?;
    crate::config_error::ensure(
        &format!("modes.{default}.branch"),
        default_mode
            .and_then(|mode| mode.branch)
            .is_none_or(|branch| branch),
        format_args!(
            "modes.{default}.branch must be true: shoal start without --mode opens a \
         workspace on a branch; define another mode for workspaces at a commit"
        ),
    )?;
    for (name, rule) in &config.rules {
        crate::config_error::at(&["rules", name], crate::validate::name("rule", name))?;
        crate::config_error::at(
            &["rules", name, "text"],
            crate::placeholders::refuse_renamed(
                format_args!("rules.{name}.text"),
                rule.text.as_deref().unwrap_or_default(),
            ),
        )?;
    }
    Ok(())
}

/// What a layer changes of a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeChange {
    /// Only its `[modes.<name>.agents]`.
    Agents,
    Mode,
}

/// Refuse to change a mode Shoal relies on. The review mode's agents choose
/// the reviewer, which leaves what the review requests rely on.
fn ensure_configurable(name: &ModeName, changes: ModeChange) -> Result<()> {
    ensure!(
        !name.is_built_in_space_mode(),
        "mode {name} is built in, and config cannot change it; give your own mode \
         another name to keep it"
    );
    ensure!(
        *name != ModeName::REVIEW || changes == ModeChange::Agents,
        "mode {name} is built in, and config can change only [modes.{name}.agents]; give your \
         own mode another name to keep it"
    );
    Ok(())
}

/// Refuse a start in mode `name` that only a built-in space has.
pub fn ensure_startable(name: &ModeName) -> Result<()> {
    ensure!(
        *name != ModeName::ROOT,
        "mode {name} is space 0's, which stands for the user; no agent starts in it"
    );
    ensure!(
        *name != ModeName::SYSTEM,
        "mode {name} is the system space's, which holds the machine's own work; no agent \
         starts in it"
    );
    Ok(())
}

pub fn ensure_startable_in<M>(modes: &BTreeMap<String, M>, name: &ModeName) -> Result<()> {
    ensure_startable(name)?;
    get(modes, name).map(drop)
}

pub fn get<'a, M>(modes: &'a BTreeMap<String, M>, name: &ModeName) -> Result<&'a M> {
    modes
        .get(name.as_str())
        .with_context(|| format!("no mode {name}; [modes.{name}] in config defines one"))
}

pub fn shapes(modes: &BTreeMap<String, Mode>) -> ModeShapes {
    let shape = |mode: &Mode| ModeShape {
        worktree: mode.worktree.works_in_one(),
        branch: mode.branch,
        repository: mode.repository,
        weight: mode.weight,
        label: mode.label.clone(),
    };
    (modes.iter())
        .map(|(name, mode)| (name.clone(), shape(mode)))
        .collect()
}

pub fn placed(modes: &BTreeMap<String, Mode>) -> Vec<placement::Mode> {
    let placed = |(name, mode): (&String, &Mode)| placement::Mode {
        name: name.clone(),
        worktree: mode.worktree.works_in_one(),
        branch: mode.branch,
        repository: mode.repository,
        label: mode.label.clone(),
        weight: mode.weight,
        without_outputs: !mode.outputs().is_seeded(),
    };
    modes.iter().map(placed).collect()
}

impl Mode {
    pub fn outputs(&self) -> BuildOutputs {
        BuildOutputs::of(self.builds)
    }
}

/// The permissions mode `name` sets in config, none for a mode no TOML
/// layer defines, and those Shoal's mode of that name has by default, which
/// `[permissions]` overrides.
pub(crate) fn permission_layers(
    modes: &BTreeMap<String, Mode>,
    name: &ModeName,
) -> (PermissionsConfig, PermissionsConfig) {
    // A mode only a Markdown file names, which the daemon's settings leave
    // out, configures no permissions.
    let configured = modes.get(name.as_str()).map(|mode| mode.permissions);
    (configured.unwrap_or_default(), built_in_permissions(name))
}

/// The permissions Shoal's mode `name` has where config sets none: a
/// worker's are the keys' defaults, the modes that coordinate open and
/// decide their children's issues elsewhere, a reviewer only writes its
/// review, an auditor opens issues but no PRs, `configure` also administers
/// Shoal, and `orchestrate` does what the user would and reaches every
/// space; a mode Shoal does not ship has none.
fn built_in_permissions(name: &ModeName) -> PermissionsConfig {
    match name {
        name if *name == ModeName::ORCHESTRATE => PermissionsConfig::ORCHESTRATING,
        name if [ModeName::CHAT, ModeName::PLAN, ModeName::COORDINATE].contains(name) => {
            PermissionsConfig::COORDINATING
        }
        name if *name == ModeName::CONFIGURE => PermissionsConfig::CONFIGURING,
        name if *name == ModeName::REVIEW => PermissionsConfig::REVIEWING,
        name if *name == ModeName::AUDIT => PermissionsConfig::AUDITING,
        _ => PermissionsConfig::default(),
    }
}

/// Refuse a mode that names a rule no layer defines, a worktree without a
/// repository, or a label another mode has, once they combine.
pub(crate) fn check(modes: &BTreeMap<String, Mode>, rules: &BTreeMap<String, Rule>) -> Result<()> {
    check_rules(modes, |rule| rules.contains_key(rule))
}

pub(crate) fn check_rules(
    modes: &BTreeMap<String, Mode>,
    defines_rule: impl Fn(&str) -> bool,
) -> Result<()> {
    let mut labelled = BTreeMap::new();
    for (name, mode) in modes {
        if let Some(label) = &mode.label
            && let Some(first) = labelled.insert(label, name)
        {
            return crate::config_error::at(
                &["modes", name, "label"],
                Err(anyhow::anyhow!(
                    "modes.{first} and modes.{name} both have label {label:?}; give each its own"
                )),
            );
        }
        crate::config_error::ensure_combination(
            &[&["modes", name, "worktree"], &["modes", name, "repository"]],
            mode.repository || !mode.worktree.works_in_one(),
            format_args!(
                "modes.{name}.repository = false needs worktree = false: a worktree belongs to a \
             repository"
            ),
        )?;
        if let Some(rule) = mode.rules.iter().find(|rule| !defines_rule(rule)) {
            return crate::config_error::at(
                &["modes", name, "rules"],
                Err(anyhow::anyhow!(
                    "modes.{name} names rule {rule}, which no config defines"
                )),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
