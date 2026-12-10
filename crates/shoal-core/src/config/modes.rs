use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use shoal_protocol::placement::snapshot as placement;

use crate::{
    config::{options::Options, permissions::PermissionsConfig, repo::RepoConfig},
    model::{ModeSpace, SpaceMode},
};

pub use shoal_protocol::config::modes::{ModeName, ModeShape, ModeShapes};
pub use shoal_protocol::placement::snapshot::Weight;

pub const REVIEW_RULE: &str = "review";
const SETUP_INSTRUCTIONS: &str = include_str!("modes/setup.md");
const WORK_RULE: &str = "work";

const WORKER_IDLE_WAKE_MINUTES: u64 = 60;
const MAX_IDLE_WAKE_MINUTES: u64 = 365 * 24 * 60;

pub(super) const MODES_DIR: &str = "modes";
pub(super) const RULES_DIR: &str = "rules";

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Mode)]
pub struct ModeConfig {
    #[option(resolve = worktree_or_repository -> bool)]
    pub(crate) worktree: Option<bool>,
    /// False opens a new workspace at a commit, without a branch or setup.
    #[option(default = true)]
    pub(crate) branch: Option<bool>,
    /// Only a mode without a worktree may have none.
    #[option(default = true)]
    pub(crate) repository: Option<bool>,
    #[option(list)]
    pub(crate) rules: Vec<String>,
    #[option(template, default = String::new())]
    pub(crate) instructions: Option<String>,
    pub(crate) focus: Option<bool>,
    #[option(default = 0)]
    pub(crate) idle_wake_minutes: Option<u64>,
    #[option(section)]
    pub(crate) permissions: PermissionsConfig,
    #[option(default = Weight::Heavy)]
    pub weight: Option<Weight>,
    pub label: Option<String>,
}

/// A mode no layer gives a `worktree` opens one exactly when it has a
/// repository.
fn worktree_or_repository(worktree: Option<bool>, mode: &ModeConfig) -> Result<bool> {
    Ok(worktree.or(mode.repository).unwrap_or(true))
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
/// `work` rule first; the chats that wait for the user's input take the
/// terminal, and only the worker is woken while it stays idle.
pub fn built_in_modes() -> BTreeMap<String, ModeConfig> {
    let mode = |name: &ModeName, worktree, shared: &[ModeName], instructions: &str| ModeConfig {
        worktree: Some(worktree),
        branch: None,
        repository: None,
        rules: std::iter::once(WORK_RULE)
            .chain(shared.iter().chain([name]).map(ModeName::as_str))
            .map(str::to_owned)
            .collect(),
        instructions: Some(instructions.to_owned()),
        focus: None,
        idle_wake_minutes: None,
        permissions: PermissionsConfig::default(),
        // The chats wait for the user, not for the machine, also when a
        // layer has them open a worktree.
        weight: Some(match worktree {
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
                    true,
                    &[],
                    include_str!("modes/worker.md"),
                )
            },
        ),
        (
            ModeName::CHAT.into(),
            focused(mode(&ModeName::CHAT, false, &[], "")),
        ),
        (
            ModeName::PLAN.into(),
            focused(mode(
                &ModeName::PLAN,
                false,
                &chat,
                include_str!("modes/plan.md"),
            )),
        ),
        (
            ModeName::COORDINATE.into(),
            mode(
                &ModeName::COORDINATE,
                false,
                &chat,
                include_str!("modes/coordinate.md"),
            ),
        ),
        (
            ModeName::ORCHESTRATE.into(),
            ModeConfig {
                repository: Some(false),
                ..focused(mode(&ModeName::ORCHESTRATE, false, &chat, ""))
            },
        ),
        (
            ModeName::CONFIGURE.into(),
            ModeConfig {
                repository: Some(false),
                ..focused(mode(&ModeName::CONFIGURE, false, &chat, ""))
            },
        ),
        (ModeName::REVIEW.into(), review_mode()),
        (
            ModeName::AUDIT.into(),
            ModeConfig {
                branch: Some(false),
                weight: Some(Weight::Light),
                ..mode(&ModeName::AUDIT, true, &[], "")
            },
        ),
    ])
}

/// The reviewer's mode: a light agent in a workspace at the commit it
/// reviews, told how to write a review, whose style the `review` rule
/// gives. Shoal's review requests rely on its shape, so no layer changes it.
fn review_mode() -> ModeConfig {
    ModeConfig {
        worktree: Some(true),
        branch: None,
        repository: None,
        rules: vec![REVIEW_RULE.to_owned()],
        instructions: Some(include_str!("modes/review.md").to_owned()),
        focus: None,
        idle_wake_minutes: None,
        permissions: PermissionsConfig::default(),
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
            rule(crate::config::templates::review_base()),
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
/// the default mode's worktree, which it always opens.
pub(crate) fn validate(config: &RepoConfig) -> Result<()> {
    for (name, mode) in &config.modes {
        crate::validate::name("mode", name)?;
        ensure_configurable(&name.as_str().into())?;
        ensure!(
            mode.idle_wake_minutes
                .is_none_or(|minutes| minutes <= MAX_IDLE_WAKE_MINUTES),
            "modes.{name}.idle_wake_minutes must be at most {MAX_IDLE_WAKE_MINUTES}"
        );
    }
    let default = ModeName::DEFAULT;
    let default_mode = config.modes.get(default.as_str());
    ensure!(
        default_mode
            .and_then(|mode| mode.worktree)
            .is_none_or(|worktree| worktree),
        "modes.{default}.worktree must be true: shoal start without --mode opens a \
         worktree; define another mode for chats"
    );
    ensure!(
        default_mode
            .and_then(|mode| mode.branch)
            .is_none_or(|branch| branch),
        "modes.{default}.branch must be true: shoal start without --mode opens a \
         workspace on a branch; define another mode for workspaces at a commit"
    );
    for name in config.rules.keys() {
        crate::validate::name("rule", name)?;
    }
    Ok(())
}

fn ensure_configurable(name: &ModeName) -> Result<()> {
    ensure!(
        *name != ModeName::SETUP && *name != ModeName::REVIEW && !name.is_built_in_space_mode(),
        "mode {name} is built in, and config cannot change it; give your own mode \
         another name to keep it"
    );
    Ok(())
}

/// Refuse a start in mode `name` that only its own commands make, or that
/// only a built-in space has.
pub fn ensure_startable(name: &ModeName) -> Result<()> {
    ensure!(
        *name != ModeName::SETUP,
        "mode {name} starts only with shoal repo setup or shoal config setup"
    );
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
        worktree: mode.worktree,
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
        worktree: mode.worktree,
        branch: mode.branch,
        repository: mode.repository,
        label: mode.label.clone(),
        weight: mode.weight,
    };
    modes.iter().map(placed).collect()
}

/// The mode `name` of the space `space` describes: a setup space's
/// [`setup_base`] with the setup instructions, never woken while idle
/// since it waits for the user, else the mode `modes` defines.
pub(crate) fn resolve<'a>(
    modes: &'a BTreeMap<String, Mode>,
    name: &ModeName,
    space: ModeSpace,
) -> Result<Cow<'a, Mode>> {
    if *name != ModeName::SETUP {
        return get(modes, name).map(Cow::Borrowed);
    }
    let base = get(modes, &setup_base(space)?)?;
    Ok(Cow::Owned(Mode {
        instructions: SETUP_INSTRUCTIONS.to_owned(),
        idle_wake_minutes: 0,
        ..base.clone()
    }))
}

/// The mode whose definition a space of `space` takes in mode `name`, as a
/// machine's settings define it: a setup's [`setup_base`], else `name`.
pub fn defining(name: &ModeName, space: ModeSpace) -> Result<ModeName> {
    match *name == ModeName::SETUP {
        true => setup_base(space),
        false => Ok(name.clone()),
    }
}

/// The mode whose worktree, reach, rules and permissions a setup space takes,
/// by what `space` has: the worker's for one with a worktree, the
/// orchestrator's for one without a repository, which sets up the global
/// config.
pub(crate) fn setup_base(space: ModeSpace) -> Result<ModeName> {
    match (space.worktree, space.repository) {
        (true, _) => Ok(ModeName::DEFAULT),
        (false, false) => Ok(ModeName::ORCHESTRATE),
        (false, true) => bail!(
            "mode {} runs in a workspace or in a chat without a repository",
            ModeName::SETUP
        ),
    }
}

/// The permissions mode `mode` sets in config, none for a mode no TOML layer
/// defines, and those Shoal's mode of that name has by default, which
/// `[permissions]` overrides; a setup mode takes both from its
/// [`setup_base`].
pub(crate) fn permission_layers(
    modes: &BTreeMap<String, Mode>,
    mode: SpaceMode,
) -> Result<(PermissionsConfig, PermissionsConfig)> {
    let name = match *mode.name == ModeName::SETUP {
        true => setup_base(mode.space)?,
        false => mode.name.clone(),
    };
    // A mode only a Markdown file names, which the daemon's settings leave
    // out, configures no permissions.
    let configured = modes.get(name.as_str()).map(|mode| mode.permissions);
    Ok((configured.unwrap_or_default(), built_in_permissions(&name)))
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
    let mut labelled = BTreeMap::new();
    for (name, mode) in modes {
        if let Some(label) = &mode.label
            && let Some(first) = labelled.insert(label, name)
        {
            bail!("modes.{first} and modes.{name} both have label {label:?}; give each its own");
        }
        ensure!(
            mode.repository || !mode.worktree,
            "modes.{name}.repository = false needs worktree = false: a worktree belongs to a \
             repository"
        );
        if let Some(rule) = mode.rules.iter().find(|rule| !rules.contains_key(*rule)) {
            bail!("modes.{name} names rule {rule}, which no config defines");
        }
    }
    Ok(())
}

pub type Files = BTreeMap<String, PathBuf>;

/// Fill one layer's omitted inline texts from the `modes/<name>.md` and
/// `rules/<name>.md` files in `directories`, where each file may be in only
/// one of them. A file names its mode or rule, which it adds when the layer
/// has none of that name. A file an inline value overrides is never read.
pub(crate) fn fill(config: &mut RepoConfig, directories: &[PathBuf]) -> Result<Files> {
    let mut files = Files::new();
    for (name, path) in markdown_files(directories, MODES_DIR)? {
        ensure_configurable(&name.as_str().into()).with_context(|| path.display().to_string())?;
        let mode = config.modes.entry(name.clone()).or_default();
        if mode.instructions.is_none() {
            mode.instructions = Some(read(&path)?);
            files.insert(format!("{MODES_DIR}.{name}.instructions"), path);
        }
    }
    for (name, path) in markdown_files(directories, RULES_DIR)? {
        let rule = config.rules.entry(name.clone()).or_default();
        if rule.text.is_none() {
            rule.text = Some(read(&path)?);
            files.insert(format!("{RULES_DIR}.{name}.text"), path);
        }
    }
    Ok(files)
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn markdown_files(
    directories: &[PathBuf],
    subdirectory: &str,
) -> Result<BTreeMap<String, PathBuf>> {
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    for directory in directories
        .iter()
        .map(|directory| directory.join(subdirectory))
    {
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("read {}", directory.display()));
            }
        };
        for entry in entries {
            let path = entry
                .with_context(|| format!("read {}", directory.display()))?
                .path();
            if path.extension().is_none_or(|extension| extension != "md") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            crate::validate::name(subdirectory.trim_end_matches('s'), name)
                .with_context(|| path.display().to_string())?;
            if let Some(first) = found.get(name) {
                bail!(
                    "both {} and {} exist; keep only one {subdirectory}/{name}.md",
                    first.display(),
                    path.display()
                );
            }
            found.insert(name.to_owned(), path);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
