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
    /// Locate the Python package for scripting Shoal commands.
    Python {
        #[command(subcommand)]
        command: PythonCommand,
    },
    /// Locate the Lua library for scripting Shoal from editors and terminals.
    Lua {
        #[command(subcommand)]
        command: LuaCommand,
    },
    /// Serve Shoal's public API to a program over JSON-RPC on standard input and output.
    Rpc(RpcArgs),
}

#[derive(Debug, Args)]
pub struct RpcArgs {
    /// Print the API's OpenRPC description and exit, without a daemon.
    #[arg(long)]
    pub schema: bool,
}

#[derive(Debug, Subcommand)]
pub enum PythonCommand {
    /// Print the directory to put on PYTHONPATH to `import shoal`.
    Path(PythonPathArgs),
}

#[derive(Debug, Args)]
pub struct PythonPathArgs {}

#[derive(Debug, Subcommand)]
pub enum LuaCommand {
    /// Install this release's Lua library and print its runtime directory.
    ///
    /// Its modules are below lua/ there: add the directory to Neovim's
    /// runtimepath, or its lua/?.lua and lua/?/init.lua to package.path.
    Path(LuaPathArgs),
}

#[derive(Debug, Args)]
pub struct LuaPathArgs {}

// `shoal skill`, which prints the skill. A doc comment here would replace
// the command's description.
#[derive(Debug, Args)]
pub struct SkillArgs {}

#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// List the skill sources and the skills in the AI tools' directories.
    Ls(SkillLsArgs),
    /// Add a skill to a skill source, which installs it on every machine.
    ///
    /// The skill's name comes from its frontmatter, else --name, else the
    /// file or folder name. Adding a name the source holds replaces that
    /// skill once you accept its diff.
    Add(SkillAddArgs),
    /// Remove a skill from its skill source, and so from every machine.
    Rm(SkillRmArgs),
}

#[derive(Debug, Args)]
pub struct SkillLsArgs {
    /// List this joined machine's instead, by the number or name shoal network ls shows, or its
    /// ID; without a value, this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
}

#[derive(Debug, Args)]
pub struct SkillAddArgs {
    /// A Markdown file, which becomes the skill's SKILL.md, or a folder
    /// that holds one.
    pub path: PathBuf,
    /// The skill's name, where its frontmatter has none.
    #[arg(long)]
    pub name: Option<String>,
    /// The skill's description, where its frontmatter has none.
    #[arg(long)]
    pub description: Option<String>,
    /// The skill source to add it to.
    #[arg(long)]
    pub source: Option<String>,
    /// Replace a skill of the same name without showing its diff.
    #[arg(short = 'y', long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct SkillRmArgs {
    pub name: String,
    /// The skill source to remove it from.
    #[arg(long)]
    pub source: Option<String>,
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
