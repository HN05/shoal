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
        approvals::{ApprovalsArgs, WithdrawArgs},
        internal::*,
        sessions::CaffeinateArgs,
        space::LogArgs,
    },
};

mod not_moved;
mod samples;

/// Pin each command's output under `output/` and its path, in a test named
/// for the command, and list the commands pinned.
macro_rules! pins {
    ($($test:ident: $command:ty => $samples:expr,)*) => {
        $(
            #[test]
            fn $test() -> Result<()> {
                pin_output::<$command>(&$samples?)
            }
        )*

        fn pinned() -> BTreeSet<String> {
            paths![$($command),*]
        }
    };
}

/// The paths of the commands.
macro_rules! paths {
    ($($command:ty),* $(,)?) => {
        BTreeSet::from([$(path_of::<$command>()),*])
    };
}

pins! {
    approvals: ApprovalsArgs => samples::approvals::shown(),
    approvals_withdraw: WithdrawArgs => samples::approvals::requests(),
    caffeinate: CaffeinateArgs => samples::caffeinate::caffeines(),
    internal_env: EnvArgs => samples::environment::exported(),
    internal_events: EventsArgs => samples::events::items(),
    log: LogArgs => samples::log::entries(),
}

/// Commands whose output only Shoal processes of the same release read,
/// which no pin holds.
fn wire() -> BTreeSet<String> {
    paths![
        AgentStateArgs,
        ApprovalDecideArgs,
        ApprovalRowsArgs,
        AttachWorkerArgs,
        ChangeArgs,
        CopyIgnoredArgs,
        DeliverArgs,
        DemoWorkerArgs,
        DetachedArgs,
        GitCredentialArgs,
        HerdrWatchArgs,
        ImportMovedArgs,
        LaunchArgs,
        MenuNextArgs,
        MenuRowsArgs,
        MergeWorkerArgs,
        OperationArgs,
        PlaceSessionsArgs,
        PlaceWatchArgs,
        PlanArgs,
        ProxyReportArgs,
        PushGateArgs,
        QueueStartArgs,
        SecretToolArgs,
        SessionArgs,
        ShowDemoArgs,
        SubagentArgs,
        SubagentStartArgs,
        TakeOverArgs,
        TurnFailedArgs,
        UnmergeWorkerArgs,
        WakeArgs,
        WorktreeCreateArgs,
        WorktreeRemoveArgs,
    ]
}

fn pin_output<C: LeafCommand>(samples: &[Printed<C>]) -> Result<()> {
    pin(&format!("{OUTPUT}/{}", C::PATH.join("/")), samples)
}

/// Where the pins of commands' output lie below the package's pins.
const OUTPUT: &str = "output";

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
fn every_leaf_command_declares_its_output() -> Result<()> {
    let declarations = Declarations {
        pinned: pinned(),
        wire: wire(),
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
    let leaves = paths(&["pinned", "wire", "listed", "bare", "moved"]);
    let declarations = Declarations {
        pinned: paths(&["pinned", "moved", "gone"]),
        wire: paths(&["wire"]),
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
    not_moved: BTreeSet<String>,
    /// The commands whose golden files exist.
    golden: BTreeSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// A leaf command neither pinned, wire, nor on the list not moved.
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
                 and pin it or mark it as wire"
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
        not_moved,
        golden,
    } = declarations;
    let declared: BTreeSet<_> = pinned.union(wire).cloned().collect();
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
