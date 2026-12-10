//! Arguments of `shoal skill` and `shoal shell`.
use std::path::PathBuf;

use clap::{Args, Subcommand};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum IntegrationCommand {
    /// Print Shoal's instructions for agents.
    Skill {
        #[command(subcommand)]
        command: Option<SkillCommand>,
        #[command(flatten)]
        args: SkillArgs,
    },
    /// Print shell integration for Bash or Zsh.
    Shell {
        #[command(subcommand)]
        command: ShellCommand,
    },
}

// `shoal skill`, which prints the skill. A doc comment here would replace
// the command's description.
#[derive(Debug, Args)]
pub struct SkillArgs {}

#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// List the skill sources and the skills in the AI tools' directories.
    Ls(SkillLsArgs),
}

#[derive(Debug, Args)]
pub struct SkillLsArgs {
    /// List this joined machine's instead, by the number or name shoal network ls shows, or its
    /// ID; without a value, this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ShellCommand {
    /// Generate shell completion scripts.
    Completions(ShellCompletionsArgs),
    Init(ShellInitArgs),
    #[command(hide = true)]
    Recover(ShellRecoverArgs),
}

#[derive(Debug, Args)]
pub struct ShellCompletionsArgs {
    #[arg(value_enum)]
    pub shell: clap_complete::Shell,
}

#[derive(Debug, Args)]
pub struct ShellInitArgs {}

#[derive(Debug, Args)]
pub struct ShellRecoverArgs {
    pub path: PathBuf,
}
