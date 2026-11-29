use std::{
    collections::BTreeSet,
    fmt,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use clap::CommandFactory;
use serde::de::DeserializeOwned;
use serde_json::Value;
use shoal_core::test_support::pins::pin;

use super::{LeafCommand, Printed};
use crate::cli::{
    Cli,
    args::{
        approvals, changes, ci, coordination, create, hub, integration, internal, items, lifecycle,
        merge, repository, resources, run, service, sessions, space, threads, transfer, workspace,
    },
};

mod not_moved;
mod samples;

/// Pin each command's output under `output/` and its path, in a test named
/// for the command, and list the commands pinned. A command's samples are
/// its golden samples file, unless a builder here writes them.
macro_rules! pins {
    ($($test:ident: $command:ty $(=> $samples:expr)?,)*) => {
        $(
            #[test]
            fn $test() -> Result<()> {
                pin_output::<$command>(&samples_of!($command $(, $samples)?)?)
            }
        )*

        fn pinned() -> BTreeSet<String> {
            paths![$($command),*]
        }
    };
}

/// The samples of a pinned command: its builder's, or else its golden file's.
macro_rules! samples_of {
    ($command:ty) => {
        golden_samples::<$command>()
    };
    ($command:ty, $samples:expr) => {
        $samples
    };
}

/// The paths of the commands.
macro_rules! paths {
    ($($command:ty),* $(,)?) => {
        BTreeSet::from([$(path_of::<$command>()),*])
    };
}

pins! {
    absorb: lifecycle::AbsorbArgs,
    acquire_containers: resources::AcquireContainersArgs,
    acquire_hold: resources::AcquireHoldArgs,
    acquire_port: resources::AcquirePortArgs,
    acquire_repo: resources::AcquireRepoArgs,
    acquire_resource: resources::AcquireResourceArgs,
    acquire_secret: resources::AcquireSecretArgs,
    acquire_sim: resources::AcquireSimArgs,
    adopt: workspace::AdoptArgs,
    alert_clear: coordination::AlertClearArgs,
    alert_list: coordination::AlertListArgs,
    alert_withdraw: coordination::AlertWithdrawArgs,
    approvals: approvals::ApprovalsArgs => samples::approvals::shown(),
    approvals_withdraw: approvals::WithdrawArgs => samples::approvals::requests(),
    caffeinate: sessions::CaffeinateArgs,
    attach: sessions::AttachArgs,
    branch_base: changes::BranchBaseArgs,
    branch_base_clear: changes::BaseClearArgs,
    branch_base_set: changes::BaseSetArgs,
    branch_delete: changes::BranchDeleteArgs,
    branch_ls: changes::BranchLsArgs,
    branch_rename: changes::BranchRenameArgs,
    catalog: resources::CatalogArgs,
    cd: workspace::CdArgs,
    changes: coordination::ChangesArgs,
    changes_claim: coordination::ChangesClaimArgs,
    changes_unclaim: coordination::ChangesUnclaimArgs,
    checkpoint: workspace::CheckpointArgs,
    ci_approve: ci::CiApproveArgs,
    ci_cancel: ci::CiCancelArgs,
    ci_ls: ci::ListArgs,
    ci_rerun: ci::CiRerunArgs,
    ci_run: ci::RunArgs,
    cleanup: lifecycle::CleanupArgs,
    cleanup_branches: lifecycle::CleanupBranchesArgs,
    cleanup_caches: lifecycle::CleanupCachesArgs,
    cleanup_spaces: lifecycle::CleanupSpacesArgs,
    config_install: service::ConfigInstallArgs,
    config_reference: service::ConfigReferenceArgs,
    config_reload: service::ConfigReloadArgs,
    config_reset: service::ConfigResetArgs,
    config_set: service::ConfigSetArgs,
    config_setup: service::ConfigSetupArgs,
    config_show: service::ConfigShowArgs,
    config_unset: service::ConfigUnsetArgs,
    conflicts: changes::ConflictsArgs,
    contribute: create::ContributeArgs,
    convert_agent: create::ConvertAgentArgs,
    convert_chat: create::ConvertChatArgs,
    convert_workspace: create::ConvertWorkspaceArgs,
    create: create::CreateArgs,
    daemon_install: service::DaemonInstallArgs,
    daemon_restart: service::DaemonRestartArgs,
    daemon_start: service::DaemonStartArgs,
    daemon_stop: service::DaemonStopArgs,
    demo: sessions::DemoArgs,
    demo_ls: sessions::DemoLsArgs,
    demo_screen: sessions::DemoScreenArgs,
    demo_send: sessions::DemoSendArgs,
    demo_start: sessions::DemoStartArgs,
    demo_stop: sessions::DemoStopArgs,
    diff: changes::DiffArgs,
    done: coordination::DoneArgs,
    files: coordination::FilesArgs,
    files_add: coordination::FilesAddArgs,
    files_rm: coordination::FilesRmArgs,
    forge_api: repository::ApiArgs,
    forge_capabilities: repository::CapabilitiesArgs,
    forge_download: repository::DownloadArgs,
    forge_reactions: repository::ReactionsArgs,
    history_sim: resources::HistorySimArgs,
    hub_join: hub::JoinArgs,
    hub_leave: hub::HubLeaveArgs,
    hub_ls: hub::HubLsArgs,
    hub_pair: hub::HubPairArgs,
    hub_revoke: hub::HubRevokeArgs,
    hub_update: hub::HubUpdateArgs,
    inbox: space::InboxArgs,
    internal_env: internal::EnvArgs => samples::environment::exported(),
    internal_events: internal::EventsArgs => samples::events::items(),
    issue_close: changes::IssueCloseArgs,
    issue_comment: changes::IssueCommentArgs,
    issue_edit: changes::IssueEditArgs,
    issue_ls: changes::IssueLsArgs,
    issue_open: changes::IssueOpenArgs,
    issue_react: changes::IssueReactArgs,
    issue_reopen: changes::IssueReopenArgs,
    leases: resources::LeasesArgs,
    link: items::LinkArgs,
    list: space::ListArgs,
    log: space::LogArgs => samples::log::entries(),
    merge: merge::MergeArgs,
    r#move: transfer::MoveArgs,
    pause: sessions::PauseArgs,
    pr_close: changes::PrCloseArgs,
    pr_comment: changes::PrCommentArgs,
    pr_edit: changes::PrEditArgs,
    pr_ls: changes::PrLsArgs,
    pr_open: changes::PrOpenArgs,
    pr_react: changes::PrReactArgs,
    pr_reopen: changes::PrReopenArgs,
    pr_reply: changes::PrReplyArgs,
    pr_resolve: changes::PrResolveArgs,
    pr_revert: changes::PrRevertArgs,
    pr_review: changes::PrReviewArgs,
    pr_reviewers: changes::PrReviewersArgs,
    pr_unresolve: changes::PrUnresolveArgs,
    pr_update: changes::PrUpdateArgs,
    priority: coordination::PriorityArgs,
    progress: coordination::ProgressArgs,
    queue: sessions::QueueArgs,
    queue_cancel: sessions::QueueCancelArgs,
    queue_start: sessions::QueueStartArgs,
    ready: items::ReadyArgs,
    refresh: workspace::RefreshArgs,
    release: resources::ReleaseEveryArgs,
    release_containers: resources::ReleaseContainersArgs,
    release_hold: resources::ReleaseHoldArgs,
    release_port: resources::ReleasePortArgs,
    release_repo: resources::ReleaseRepoArgs,
    release_resource: resources::ReleaseResourceArgs,
    release_secret: resources::ReleaseSecretArgs,
    release_sim: resources::ReleaseSimArgs,
    rename: space::RenameArgs,
    repo_add: repository::RepoAddArgs,
    repo_config: repository::RepoConfigArgs,
    repo_labels: repository::LabelsArgs,
    repo_ls: repository::RepoLsArgs,
    repo_move: repository::RepoMoveArgs,
    repo_rename: repository::RepoRenameArgs,
    repo_rm: repository::RepoRmArgs,
    repo_setup: repository::RepoSetupArgs,
    repo_share: repository::RepoShareArgs,
    repo_sync: repository::RepoSyncArgs,
    repo_unshare: repository::RepoUnshareArgs,
    restart: sessions::RestartArgs,
    restore: sessions::RestoreArgs,
    resume: sessions::ResumeArgs,
    review_cancel: changes::ReviewCancelArgs,
    review_ls: changes::ReviewLsArgs,
    review_run: changes::ReviewRunArgs,
    review_start: changes::ReviewStartArgs,
    review_submit: changes::ReviewSubmitArgs,
    rm: lifecycle::RmArgs,
    run: run::RunArgs,
    send: coordination::SendArgs,
    setup: workspace::SetupArgs,
    skill: integration::SkillArgs,
    skill_install: integration::SkillInstallArgs,
    sleep: coordination::SleepArgs,
    start: create::StartArgs,
    status: space::StatusArgs,
    stop: lifecycle::StopArgs,
    thread_add: threads::ThreadAddArgs,
    thread_forward: threads::ThreadForwardArgs,
    thread_list: threads::ThreadListArgs,
    thread_open: threads::ThreadOpenArgs,
    thread_remove: threads::ThreadRemoveArgs,
    thread_resolve: threads::ThreadResolveArgs,
    thread_switch: threads::ThreadSwitchArgs,
    trigger_ls: sessions::TriggerLsArgs,
    trigger_pause: sessions::TriggerPauseArgs,
    trigger_resume: sessions::TriggerResumeArgs,
    trigger_run: sessions::TriggerRunArgs,
    unlink: items::UnlinkArgs,
    unmerge: changes::UnmergeArgs,
    unpause: sessions::UnpauseArgs,
    update: service::UpdateArgs,
    view: items::ViewArgs,
    watch: items::WatchArgs,
}

/// Commands whose JSON only Shoal processes of the same release read, which
/// no pin holds.
fn wire() -> BTreeSet<String> {
    paths![
        internal::AgentStateArgs,
        internal::ApprovalDecideArgs,
        internal::AttachWorkerArgs,
        internal::DetachedArgs,
        internal::ImportMovedArgs,
        internal::PlaceWorkerArgs,
        internal::TurnFailedArgs,
        internal::WorktreeRemoveArgs,
    ]
}

/// Commands that print no JSON, only text or nothing, which no pin holds.
fn text() -> BTreeSet<String> {
    paths![
        integration::ShellCompletionsArgs,
        integration::ShellInitArgs,
        integration::ShellRecoverArgs,
        internal::ApprovalRowsArgs,
        internal::ChangeArgs,
        internal::CopyIgnoredArgs,
        internal::DeliverArgs,
        internal::DemoWorkerArgs,
        internal::GitCredentialArgs,
        internal::HerdrWatchArgs,
        internal::LaunchArgs,
        internal::MenuNextArgs,
        internal::MenuRowsArgs,
        internal::MergeWorkerArgs,
        internal::OperationArgs,
        internal::PlaceSessionsArgs,
        internal::PlaceWatchArgs,
        internal::PlanArgs,
        internal::ProxyReportArgs,
        internal::PushGateArgs,
        internal::QueueStartArgs,
        internal::SecretToolArgs,
        internal::SessionArgs,
        internal::ShowDemoArgs,
        internal::SubagentArgs,
        internal::SubagentStartArgs,
        internal::TakeOverArgs,
        internal::UnmergeWorkerArgs,
        internal::WakeArgs,
        internal::WorktreeCreateArgs,
        repository::RepoMenuArgs,
        service::DaemonConnectArgs,
        service::DaemonRunArgs,
        space::OpenArgs,
        workspace::EditArgs,
    ]
}

fn pin_output<C: LeafCommand>(samples: &[Printed<C>]) -> Result<()> {
    pin(&format!("{OUTPUT}/{}", C::PATH.join("/")), samples)
}

/// Where the pins of commands' output lie below the package's pins.
const OUTPUT: &str = "output";

/// The samples in `C`'s golden samples file, which decide what it prints: a
/// change to its output edits them, and the pin checks that they read back
/// as its output and take every part of it.
fn golden_samples<C: LeafCommand>() -> Result<Vec<Printed<C>>> {
    let path = (pins_dir()?.join(OUTPUT)).join(format!("{}.samples.json", C::PATH.join("/")));
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "write the samples of `shoal {}` in {}",
            path_of::<C>(),
            path.display()
        )
    })?;
    decoded(serde_json::from_str(&text).with_context(|| format!("{} is no JSON", path.display()))?)
}

fn path_of<C: LeafCommand>() -> String {
    C::PATH.join(" ")
}

/// Each sample, decoded as `T` from its JSON.
fn decoded<T: DeserializeOwned>(samples: Vec<Value>) -> Result<Vec<T>> {
    (samples.into_iter().enumerate())
        .map(|(index, sample)| {
            serde_json::from_value(sample).with_context(|| format!("decode sample {index}"))
        })
        .collect()
}

#[test]
fn every_command_prints_its_failure_the_same_way() -> Result<()> {
    let failure = anyhow::anyhow!("no space 7");
    pin("error", &[crate::cli::output::json_error(&failure)])
}

#[test]
fn every_command_prints_an_approval_it_waits_for_the_same_way() -> Result<()> {
    pin("approval", &samples::outcomes::approvals()?)
}

#[test]
fn every_command_prints_a_request_the_hub_holds_the_same_way() -> Result<()> {
    pin("held", &samples::outcomes::held()?)
}

#[test]
fn every_leaf_command_declares_its_output() -> Result<()> {
    let declarations = Declarations {
        pinned: pinned(),
        wire: wire(),
        text: text(),
        not_moved: not_moved::COMMANDS
            .iter()
            .map(ToString::to_string)
            .collect(),
        golden: golden_paths(&pins_dir()?.join(OUTPUT))?,
    };
    let refusals = refusals(&leaf_paths(), &declarations);
    let lines: Vec<String> = refusals.iter().map(ToString::to_string).collect();
    assert!(refusals.is_empty(), "{}", lines.join("\n"));
    Ok(())
}

#[test]
fn a_leaf_command_needs_a_declaration_and_golden_files_its_own() {
    let paths = |paths: &[&str]| paths.iter().map(ToString::to_string).collect();
    let leaves = paths(&["pinned", "wire", "text", "listed", "bare", "moved"]);
    let declarations = Declarations {
        pinned: paths(&["pinned", "moved", "gone"]),
        wire: paths(&["wire"]),
        text: paths(&["text"]),
        not_moved: paths(&["listed", "moved"]),
        golden: paths(&["pinned", "moved", "stray"]),
    };
    assert_eq!(
        refusals(&leaves, &declarations),
        [
            Refusal::Undeclared("bare".into()),
            Refusal::NoCommand("gone".into()),
            Refusal::Moved("moved".into()),
            Refusal::Unpinned("stray".into()),
        ]
    );
}

/// What declares each command's output, by the command's path.
struct Declarations {
    pinned: BTreeSet<String>,
    wire: BTreeSet<String>,
    text: BTreeSet<String>,
    not_moved: BTreeSet<String>,
    /// The commands whose golden files exist.
    golden: BTreeSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// A leaf command neither pinned, wire, text, nor on the list not moved.
    Undeclared(String),
    /// A declared or listed path that names no leaf command.
    NoCommand(String),
    /// A command on the list not moved that declares its output.
    Moved(String),
    /// Golden files of a command no pin holds.
    Unpinned(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undeclared(path) => write!(
                f,
                "`shoal {path}` declares no output: implement LeafCommand for its arguments, \
                 and pin it or mark it as wire or text"
            ),
            Self::NoCommand(path) => write!(f, "`shoal {path}` is no leaf command"),
            Self::Moved(path) => write!(
                f,
                "`shoal {path}` declares its output: take it off the commands not moved"
            ),
            Self::Unpinned(path) => write!(f, "no pin holds the golden files of `{path}`"),
        }
    }
}

fn refusals(leaves: &BTreeSet<String>, declarations: &Declarations) -> Vec<Refusal> {
    let Declarations {
        pinned,
        wire,
        text,
        not_moved,
        golden,
    } = declarations;
    let declared: BTreeSet<_> = (pinned.iter().chain(wire).chain(text)).cloned().collect();
    let named: BTreeSet<_> = declared.union(not_moved).cloned().collect();
    let undeclared = leaves.difference(&named).cloned().map(Refusal::Undeclared);
    let no_command = named.difference(leaves).cloned().map(Refusal::NoCommand);
    let moved = not_moved
        .intersection(&declared)
        .cloned()
        .map(Refusal::Moved);
    let unpinned = golden.difference(pinned).cloned().map(Refusal::Unpinned);
    undeclared
        .chain(no_command)
        .chain(moved)
        .chain(unpinned)
        .collect()
}

/// The path of each command that runs: one without subcommands, or whose
/// subcommand is optional.
fn leaf_paths() -> BTreeSet<String> {
    let mut root = Cli::command();
    // Subcommands are deferred until their command is built.
    root.build();
    let mut paths = BTreeSet::new();
    for command in root.get_subcommands() {
        collect_leaves(command, &mut vec![], &mut paths);
    }
    paths
}

fn collect_leaves(command: &clap::Command, above: &mut Vec<String>, paths: &mut BTreeSet<String>) {
    above.push(command.get_name().to_owned());
    if !command.has_subcommands() || !command.is_subcommand_required_set() {
        paths.insert(above.join(" "));
    }
    for subcommand in command.get_subcommands() {
        collect_leaves(subcommand, above, paths);
    }
    above.pop();
}

fn pins_dir() -> Result<PathBuf> {
    // Read at run time, as the pins are.
    let package = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
    Ok(Path::new(&package).join("tests/pins"))
}

/// The command path each golden file below `dir` names: its path below
/// `dir`, without its suffix, by spaces.
fn golden_paths(dir: &Path) -> Result<BTreeSet<String>> {
    let mut paths = BTreeSet::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).with_context(|| format!("read {}", next.display()))? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let relative = path.strip_prefix(dir)?.to_string_lossy().into_owned();
            let named = [".schema.json", ".samples.json"]
                .iter()
                .find_map(|suffix| relative.strip_suffix(suffix))
                .unwrap_or(&relative);
            paths.insert(named.replace('/', " "));
        }
    }
    Ok(paths)
}
