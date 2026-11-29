//! Arguments of `shoal skill` and `shoal shell`.
use std::path::PathBuf;

use clap::{Args, Subcommand};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum IntegrationCommand {
    /// Show or install Shoal instructions for agents.
    Skill {
        #[command(flatten)]
        args: SkillArgs,
        #[command(subcommand)]
        command: Option<SkillCommand>,
    },
    /// Print shell integration for Bash or Zsh.
    Shell {
        #[command(subcommand)]
        command: ShellCommand,
    },
}

// `shoal skill` without a subcommand, which prints the skill. A doc comment
// here would replace the command's description.
#[derive(Debug, Args)]
pub struct SkillArgs {}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum SkillCommand {
    /// Install or refresh the bundled skills for configured AI tools (no daemon needed).
    Install(SkillInstallArgs),
}

#[derive(Debug, Args)]
pub struct SkillInstallArgs {
    /// Install for one AI tool, or all configured tools by default.
    #[arg(default_value = "all")]
    pub agent: String,
    /// Replace skills changed since Shoal installed them without asking.
    #[arg(long)]
    pub force: bool,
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
