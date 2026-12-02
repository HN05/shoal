//! The decisions of each step that settles a start, over what the step
//! read: the value it settles, what it leaves open for the caller to pick,
//! or the refusal.
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::launches::{
    ItemChoice, LabelledMode, Launch, SeveralModes, SpaceChoice,
    settling::{
        Dialogue, ModeOption, OpenChoice, OriginOption, PickedSource, SpacePurpose, Starts,
    },
};
use shoal_protocol::space_names::SpaceSelector;

use crate::launches::origins::Listed;
use crate::{
    agent::Agent,
    config::modes::{ModeName, ModeShape, ModeShapes},
    forge::items::link::ItemKind,
    model::{Repository, SpaceKind},
    protocol::ConfigTarget,
};
use shoal_core::launches::{self, fit::ModeFit, source};

/// What a step decides when it refuses nothing.
#[derive(Debug)]
pub(super) enum Step<T> {
    Settled(T),
    Open(OpenChoice),
}

/// What the caller of a round can answer.
#[derive(Debug, Clone, Copy)]
pub(super) struct Asks {
    /// It picks among options.
    pub picks: bool,
    /// It answers yes or no, or types text.
    pub prompts: bool,
    /// It registers a repository the launch names that none is, as only
    /// the user's own terminal does, for a start below no space in a
    /// repository, which would take that space's.
    pub registers: bool,
}

impl Asks {
    /// A caller `registers` repositories where its terminal may, as the
    /// user's does.
    pub(super) fn of(dialogue: &Dialogue, registers: bool, below_repository: bool) -> Self {
        let prompts = dialogue.answers.prompts();
        Self {
            picks: dialogue.answers.picks(),
            prompts,
            registers: prompts && registers && !below_repository,
        }
    }
}

/// Refuse what the arguments alone refuse, deciding whether a number names
/// an issue. A creation asks again for the name of the branch it was given
/// in the dialogue where that name is refused.
pub(super) fn arguments(launch: &mut Launch, dialogue: &Dialogue) -> Result<Step<()>> {
    if let Err(error) = launches::ensure_arguments_fit(launch) {
        return match typed_branch(launch, dialogue) {
            true => Ok(Step::Open(OpenChoice::BranchName {
                refused: Some(format!("{error:#}")),
            })),
            false => Err(error),
        };
    }
    launch.target = launches::decided_target(launch)?;
    Ok(Step::Settled(()))
}

/// Whether the launch's branch is the one the caller typed for a new
/// workspace a creation makes.
fn typed_branch(launch: &Launch, dialogue: &Dialogue) -> bool {
    let new_branch = dialogue.source == Some(PickedSource::NewBranch);
    dialogue.starts == Starts::Workspace && new_branch && launch.branch.is_some()
}

/// Whether `launch` names its repository, by `--repo` or positionally.
pub(super) fn names_repository(launch: &Launch) -> Result<bool> {
    use shoal_protocol::launches::StartTarget::Repository;
    let positional = launches::decided_target(launch)?;
    Ok(launch.repository.is_some() || matches!(positional, Some(Repository(_))))
}

/// The repository the launch names, links or inherits, as a step found it.
#[derive(Debug)]
pub(super) enum Found {
    Repository(Option<RepositoryId>),
    /// One only other machines of the hub register, by the URL of its
    /// origin.
    Elsewhere(String),
    /// A checkout or URL it names that no registered repository is,
    /// refused with `refusal`.
    Unregistered {
        source: String,
        refusal: anyhow::Error,
    },
}

/// The repository a start goes in, as its caller's machine settles it
/// before the machine it goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Chosen {
    /// This machine's.
    Here(RepositoryId),
    /// One only other machines register, by the URL of its origin, which
    /// the machine the start goes to registers where it has none.
    Elsewhere(String),
}

/// A caller that registers repositories is asked whether to register an
/// unregistered one.
pub(super) fn registration(found: Found, asks: Asks) -> Result<Step<Option<Chosen>>> {
    match found {
        Found::Repository(found) => Ok(Step::Settled(found.map(Chosen::Here))),
        Found::Elsewhere(url) => Ok(Step::Settled(Some(Chosen::Elsewhere(url)))),
        Found::Unregistered { source, refusal } if asks.registers => {
            let refusal = format!("{refusal:#}");
            Ok(Step::Open(OpenChoice::Registration { source, refusal }))
        }
        Found::Unregistered { refusal, .. } => Err(refusal),
    }
}

/// The repositories a caller picks among: this machine's, then the origins
/// only other machines register.
#[derive(Debug, Default)]
pub(super) struct RepositoryOptions {
    pub here: Vec<Repository>,
    pub elsewhere: Vec<OriginOption>,
}

/// The repository of a start that `needs` one and found none, which the
/// caller picks among `options` where it `picks`, the only one without
/// asking. A start that `stays` on the caller's machine may be made in a
/// checkout instead.
pub(super) fn repository(
    found: Option<Chosen>,
    (needs, picks, stays): (bool, bool, bool),
    mut options: RepositoryOptions,
) -> Result<Step<Option<Chosen>>> {
    if found.is_some() || !needs {
        return Ok(Step::Settled(found));
    }
    match (options.here.len(), options.elsewhere.len(), picks) {
        (1, 0, true) => return Ok(Step::Settled(Some(Chosen::Here(options.here.remove(0).id)))),
        (0, 1, true) => {
            return Ok(Step::Settled(Some(Chosen::Elsewhere(
                options.elsewhere.remove(0).url,
            ))));
        }
        (_, _, true) => {
            return Ok(Step::Open(OpenChoice::Repository {
                options: options.here,
                elsewhere: options.elsewhere,
            }));
        }
        _ => {}
    }
    match stays {
        true => bail!(
            "no current registered repository; pass --repo <repository> or a forge URL, or run it in a registered checkout"
        ),
        false => bail!("name the repository with --repo <repository>"),
    }
}

/// The repository a start that `needs` one goes in on the machine that
/// settles the rest: the one it found, else the one it carries by its
/// origin, which this machine registers as it launches the start. It never
/// looks for one of its own.
pub(super) fn needed_repository(
    found: Option<RepositoryId>,
    needs: bool,
    carries_origin: bool,
) -> Result<Option<RepositoryId>> {
    anyhow::ensure!(
        found.is_some() || !needs || carries_origin,
        "name the repository with --repo <repository>"
    );
    Ok(found)
}

/// A repository this machine registers, with the key machines match its
/// origin by, if it has one.
pub(super) struct Registered {
    pub repository: Repository,
    pub origin: Option<String>,
}

/// The repositories a start may go in: all of this machine's, then each
/// origin only other machines register, with their names. Where the start
/// names a machine, `only` that machine's, those shared with the hub's
/// machines included.
pub(super) fn repository_options(
    here: Vec<Registered>,
    listed: Vec<Listed>,
    only: Option<&shoal_ids::member_ids::MemberId>,
) -> RepositoryOptions {
    let goes =
        |listed: &Listed| only.is_none_or(|only| listed.shared || &listed.machine_id == only);
    let there: Vec<&Listed> = listed.iter().filter(|listed| goes(listed)).collect();
    let keys = |listed: &Vec<&Listed>| -> Vec<String> {
        (listed.iter())
            .filter_map(|listed| listed.origin.clone())
            .collect()
    };
    let there_keys = keys(&there);
    let here: Vec<Registered> = (here.into_iter())
        .filter(|registered| {
            only.is_none()
                || registered.repository.shared_url.is_some()
                || (registered.origin.as_ref()).is_some_and(|origin| there_keys.contains(origin))
        })
        .collect();
    let here_keys: Vec<&String> = here
        .iter()
        .filter_map(|registered| registered.origin.as_ref())
        .collect();
    let mut elsewhere: Vec<OriginOption> = Vec::new();
    for listed in there {
        let (Some(origin), Some(url)) = (&listed.origin, &listed.url) else {
            continue;
        };
        if here_keys.contains(&origin) {
            continue;
        }
        let same = |option: &&mut OriginOption| {
            shoal_protocol::repository::url_key(&option.url) == *origin
        };
        match elsewhere.iter_mut().find(same) {
            Some(option) if !option.machines.contains(&listed.machine) => {
                option.machines.push(listed.machine.clone())
            }
            Some(_) => {}
            None => elsewhere.push(OriginOption {
                url: url.clone(),
                name: listed.name.clone(),
                machines: vec![listed.machine.clone()],
            }),
        }
    }
    RepositoryOptions {
        here: here
            .into_iter()
            .map(|registered| registered.repository)
            .collect(),
        elsewhere,
    }
}

/// The first item the launch asks for without naming it.
pub(super) fn picked_item(launch: &Launch) -> Option<Picked> {
    let picks = |choice: &Option<ItemChoice>| *choice == Some(ItemChoice::Pick);
    if picks(&launch.issue) {
        Some(Picked::Item(ItemKind::Issue))
    } else if picks(&launch.pr) {
        Some(Picked::Item(ItemKind::Pr))
    } else {
        picks(&launch.ci).then_some(Picked::Run)
    }
}

/// What a launch asks for without naming it, which a terminal picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Picked {
    Item(ItemKind),
    Run,
}

impl Picked {
    /// The refusal of a pick that no terminal makes, naming the flag that
    /// names the item.
    pub(super) fn unpicked(self) -> anyhow::Error {
        let (what, flag) = match self {
            Self::Item(ItemKind::Pr) => ("pr", "--pr <PR>"),
            Self::Item(_) => ("issue", "--issue <ISSUE>"),
            Self::Run => ("ci", "--ci <RUN>"),
        };
        anyhow::anyhow!("missing {what}; pass {flag} in non-interactive mode")
    }

    /// The refusal of a pick without a repository to pick in.
    pub(super) fn without_repository(self) -> anyhow::Error {
        let noun = match self {
            Self::Item(ItemKind::Pr) => "pull requests",
            Self::Item(_) => "issues",
            Self::Run => "CI runs",
        };
        anyhow::anyhow!("name the repository whose {noun} to pick from")
    }
}

/// The copy a launch asks for: the one `--copy` names, else, for a
/// `--checkpoint` alone, the workspace it is made in.
pub(super) fn copy_source(launch: &Launch) -> Option<SpaceChoice> {
    (launch.copy.clone()).or_else(|| launch.checkpoint.as_ref().map(|_| SpaceChoice::Current))
}

/// Where a start was made: the `spaces` its caller's scope reaches, each
/// with its worktree where it is a workspace, its directory's worktree
/// `root`, and the caller's `own` space.
pub(super) struct MadeIn<'a> {
    pub spaces: &'a [(SpaceId, Option<PathBuf>)],
    pub root: Option<&'a Path>,
    pub own: &'a SpaceId,
}

impl MadeIn<'_> {
    /// The space a bare flag for `purpose` names: the workspace whose
    /// worktree is the start's directory, else the caller's own space, as a
    /// command's target falls back. `--in` and `--copy` take only a
    /// workspace; `--fork` forks any space's session, a chat's too.
    pub(super) fn space_for(&self, purpose: SpacePurpose) -> Option<SpaceId> {
        let at_root = self.root.and_then(|root| {
            (self.spaces.iter()).find(|(_, worktree)| worktree.as_deref() == Some(root))
        });
        let takes =
            |worktree: &Option<PathBuf>| purpose == SpacePurpose::Fork || worktree.is_some();
        let own = || (self.spaces.iter()).find(|(id, worktree)| id == self.own && takes(worktree));
        at_root.or_else(own).map(|(id, _)| id.clone())
    }
}

/// The space a bare flag for `purpose` names: the one the start was
/// `made_in`, else one the caller picks, else refused, naming the flag.
pub(super) fn made_in_space(
    made_in: Option<SpaceId>,
    purpose: SpacePurpose,
    picks: bool,
) -> Result<Step<SpaceSelector>> {
    if let Some(space) = made_in {
        return Ok(Step::Settled(SpaceSelector::Id(space)));
    }
    if picks {
        return Ok(Step::Open(OpenChoice::Space { purpose }));
    }
    let named = match purpose {
        SpacePurpose::In => "the workspace to start in with --in <workspace>",
        SpacePurpose::Copy => "the one to copy with --copy <workspace>",
        SpacePurpose::Fork => "the space whose agent it forks with --parent <space>",
    };
    bail!("the start was made in no workspace; name {named}")
}

/// Where the session a fork starts from comes from.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ForkSource {
    Named {
        space: SpaceSelector,
        keeps_parent: bool,
    },
    /// The space the start was made in.
    MadeIn { keeps_parent: bool },
}

/// The space whose agent's session a fork starts from: the one `choice`
/// names, else the one the start copies, else the one it was made in for a
/// start in an existing workspace, else the one it goes below. A start that
/// copies or goes into an existing workspace keeps its parent; another goes
/// below the space it forks.
pub(super) fn fork_source(launch: &Launch, choice: SpaceChoice) -> ForkSource {
    let keeps_parent = launch.copy.is_some() || launch.in_workspace.is_some();
    let named = |space: &SpaceSelector| ForkSource::Named {
        space: space.clone(),
        keeps_parent,
    };
    if let SpaceChoice::Space(space) = &choice {
        return named(space);
    }
    match (&launch.copy, &launch.in_workspace, &launch.parent) {
        (Some(SpaceChoice::Space(copied)), _, _) => named(copied),
        (Some(SpaceChoice::Current), _, _) | (None, Some(_), _) | (None, None, None) => {
            ForkSource::MadeIn { keeps_parent }
        }
        (None, None, Some(parent)) => named(parent),
    }
}

/// `launch` as its checks take it: without the parent settling took from a
/// scoped caller's own space, which they infer again where a new space needs
/// one, so it is no `--parent` that a start into an existing workspace
/// refuses.
pub(super) fn as_named(launch: &Launch, names_parent: bool) -> Launch {
    let parent = launch.parent.clone().filter(|_| names_parent);
    Launch {
        parent,
        ..launch.clone()
    }
}

/// Whether a caller that `prompts` chooses between resuming and replacing
/// the stopped agent that refused the launch with `error`.
pub(super) fn asks_about_stopped(error: &anyhow::Error, prompts: bool) -> bool {
    prompts && crate::refusal::Reason::of(error) == Some(crate::refusal::Reason::StoppedAgent)
}

/// The mode a start takes before the daemon checks the rest: the one it
/// names, else the one its item's labels call for, else one picked where
/// the caller picks, else the default. Several labelled modes refuse a
/// start whose caller does not pick.
pub(super) fn mode(
    named: Option<ModeName>,
    labelled: LabelledMode,
    picks: bool,
    default: ModeName,
) -> Result<ModeChoice> {
    if let Some(mode) = named {
        return Ok(ModeChoice::Named(mode));
    }
    Ok(match (labelled, picks) {
        (LabelledMode::Called(mode), _) => ModeChoice::Named(mode),
        (LabelledMode::Several(several), true) => ModeChoice::Pick(Some(several)),
        (LabelledMode::Several(several), false) => return Err(several.into()),
        (LabelledMode::Unlabelled, true) => ModeChoice::Pick(None),
        (LabelledMode::Unlabelled, false) => ModeChoice::Named(default),
    })
}

/// The mode a start takes, or the modes the caller picks among.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ModeChoice {
    Named(ModeName),
    /// Among those that fit, only those of the labels that call for
    /// several where they do.
    Pick(Option<SeveralModes>),
}

impl ModeChoice {
    pub(super) fn named(&self) -> Option<&ModeName> {
        match self {
            Self::Named(mode) => Some(mode),
            Self::Pick(_) => None,
        }
    }
}

/// The mode among `modes` that fit `fit`, and the labelled ones of
/// `several`: the only one without asking, else open with the usual mode of
/// that kind first, so the default stays the picker's first entry.
pub(super) fn picked_mode(
    modes: &ModeShapes,
    fit: ModeFit,
    several: Option<&SeveralModes>,
) -> Result<Step<ModeName>> {
    let usual = match fit.kind {
        Some(SpaceKind::Chat) => ModeName::CHAT,
        _ => ModeName::DEFAULT,
    };
    let labelled = |name: &str| {
        several.is_none_or(|several| several.modes.iter().any(|(mode, _)| mode.as_str() == name))
    };
    let mut options: Vec<ModeOption> = (modes.iter())
        .filter(|(name, mode)| fit.admits(mode) && labelled(name))
        .map(|(name, mode)| ModeOption {
            name: name.as_str().into(),
            kind: mode.kind,
            repository: mode.repository,
        })
        .collect();
    options.sort_by_key(|option| option.name != usual);
    match options.len() {
        0 => bail!("no mode starts this kind of space"),
        1 => Ok(Step::Settled(options.remove(0).name)),
        _ => Ok(Step::Open(OpenChoice::Mode { options })),
    }
}

/// The definition of `mode` among `modes`; none for a setup's mode, which
/// its setup settles.
pub(super) fn configured<'a>(
    launch: &Launch,
    mode: &ModeName,
    modes: &'a ModeShapes,
) -> Result<Option<&'a ModeShape>> {
    match launch.setup {
        Some(_) => Ok(None),
        None => crate::config::modes::get(modes, mode).map(Some),
    }
}

/// Whether a mode so defined starts its agent as a workspace's worker; a
/// setup's mode, which its setup settles, does not here.
pub(super) fn starts_workspace(configured: Option<&ModeShape>) -> bool {
    configured.is_some_and(|mode| mode.kind == SpaceKind::Workspace)
}

/// Whose settings a start runs under, as its launch's `home_settings`
/// reads them, or that the branch it names decides.
#[derive(Debug)]
pub(super) enum StartTarget {
    Settled(ConfigTarget),
    /// The existing workspace that has the branch the launch names, else
    /// its repository's, else the global config.
    OfBranch,
}

/// The global config for a mode `without_repository`; the repository's for
/// a chat `hosted` in a workspace's worktree; else the `workspace`'s the
/// start goes into; else what its branch decides.
pub(super) fn start_target(
    without_repository: bool,
    hosted: bool,
    workspace: Option<SpaceSelector>,
    found: Option<&RepositoryId>,
) -> StartTarget {
    if without_repository {
        return StartTarget::Settled(ConfigTarget::Global);
    }
    if hosted {
        return StartTarget::Settled(match found {
            Some(repository) => ConfigTarget::Repository(repository.clone().into()),
            None => ConfigTarget::Global,
        });
    }
    match workspace {
        Some(workspace) => StartTarget::Settled(ConfigTarget::Space(workspace)),
        None => StartTarget::OfBranch,
    }
}

/// Whether `launch` starts a chat in the worktree of the existing workspace
/// it names, in the mode it names, which `modes` define.
pub(super) fn hosts_chat(launch: &Launch, modes: &ModeShapes) -> bool {
    let mode = (launch.mode.as_ref()).and_then(|mode| modes.get(mode.as_str()));
    launch.in_workspace.is_some() && mode.is_some_and(|mode| mode.kind == SpaceKind::Chat)
}

/// Whether the existing workspace a start goes into links an issue, which
/// prompts its agent where the launch names nothing to start on.
pub(super) fn links_issue(workspace: Option<&crate::model::Workspace>) -> bool {
    workspace.is_some_and(|workspace| workspace.links.issue().is_some())
}

/// Refuse what the kind of space `mode` starts cannot take.
pub(super) fn ensure_fits(launch: &Launch, mode: &ModeName, modes: &ModeShapes) -> Result<()> {
    match configured(launch, mode, modes)? {
        Some(configured) => launches::ensure_fits(launch, configured.kind, Some(mode)),
        None => Ok(()),
    }
}

/// What a new workspace starts from where the launch names nothing: what
/// the caller picks, else a start begins as a chat and a creation is
/// refused. A creation whose caller picked a new branch asks its name.
pub(super) fn source(launch: &Launch, dialogue: &Dialogue, asks: bool) -> Result<Source> {
    let creates = dialogue.starts == Starts::Workspace;
    let unnamed = match creates {
        true => source::names_no_branch(launch),
        false => source::names_nothing(launch),
    };
    if !(unnamed && asks) {
        return settled_source(launch, creates);
    }
    match (dialogue.source, creates) {
        (None, _) => Ok(Source::Pick),
        (Some(PickedSource::ExistingBranch), _) => Ok(Source::Branch),
        (Some(PickedSource::NewBranch), true) => Ok(Source::Name),
        (Some(PickedSource::NewBranch), false) => settled_source(launch, creates),
    }
}

/// What the source step leaves to the caller.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Source {
    Settled,
    /// The source: a new branch, an existing one, an issue or a PR.
    Pick,
    /// The existing branch the caller picked to start on.
    Branch,
    /// The name of the new branch the caller picked.
    Name,
}

/// A start that names no branch begins as a chat, and a creation needs one.
fn settled_source(launch: &Launch, creates: bool) -> Result<Source> {
    match creates {
        true => anyhow::ensure!(
            !source::names_no_branch(launch),
            "name the workspace's branch with --branch, --issue or an issue, PR or branch link"
        ),
        false => source::ensure_branch_takes(launch)?,
    }
    Ok(Source::Settled)
}

/// The agent picked among the `installed` ones, for a start that names
/// none and that no default here names one for. Without any, as for a
/// caller that does not pick, it stays unnamed for the launch, which the
/// machine it goes to resolves or refuses, naming `--agent`.
pub(super) fn agent_choice(installed: Vec<Agent>) -> Step<Option<Agent>> {
    match installed.is_empty() {
        true => Step::Settled(None),
        false => Step::Open(OpenChoice::Agent { options: installed }),
    }
}

#[cfg(test)]
mod tests;
