use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

use super::{
    context::Context as CliContext,
    output::{Palette, Style},
};

pub const INIT_COMMAND: &str = "source <(shoal shell init)";

/// Best-effort detection of the documented initialization forms; never execute
/// startup files or let an unreadable one fail service installation.
pub fn init_configured(home: &Path, zsh_directory: Option<&Path>) -> bool {
    [
        home.join(".bashrc"),
        zsh_directory.unwrap_or(home).join(".zshrc"),
    ]
    .iter()
    .filter_map(|path| std::fs::read_to_string(path).ok())
    .any(|contents| contents.lines().any(is_init_line))
}

fn is_init_line(line: &str) -> bool {
    let command = line
        .split('#')
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        command.trim_end_matches(';').trim_end(),
        INIT_COMMAND
            | "source <(command shoal shell init)"
            | "eval \"$(shoal shell init)\""
            | "eval \"$(command shoal shell init)\""
    )
}

/// The integration the calling shell loads: none in a process that
/// `inherits_scope`, such as an agent's, whose shell never moves, whose
/// agent tool may replay its startup functions in another shell, and whose
/// launch already imports the Python package under `state`.
pub fn init_script(inherits_scope: bool, state: &Path) -> String {
    match inherits_scope {
        true => String::new(),
        false => format!("{INIT}{}", python_search_path(state)),
    }
}

/// Put the Python package under `state` last on the shell's `PYTHONPATH`,
/// once however often the shell loads the integration.
fn python_search_path(state: &Path) -> String {
    let directory = shoal_core::python::directory(state);
    let directory = shoal_core::shell::quote(&[directory.to_string_lossy()]);
    let variable = shoal_core::python::SEARCH_PATH;
    format!(
        "case \":${{{variable}-}}:\" in\n  \
         *:{directory}:*) ;;\n  \
         *) export {variable}=\"${{{variable}:+${variable}:}}\"{directory} ;;\n\
         esac\n"
    )
}

/// Directory changes use a private data file, never shell code evaluated from
/// a repository path or command output. The wrapper works in Bash and Zsh. A
/// place Shoal opens that keeps a shell, such as a Herdr tab, exports its
/// file, which the place's shell follows once at a prompt after the worker
/// writes it.
const INIT: &str = r#"_shoal_enter_tab_workspace() {
  local shoal_destination
  { [ -n "${SHOAL_SHELL_DIRECTIVE-}" ] && [ -s "$SHOAL_SHELL_DIRECTIVE" ]; } || return 0
  IFS= read -r shoal_destination < "$SHOAL_SHELL_DIRECTIVE" || :
  command rm -f -- "$SHOAL_SHELL_DIRECTIVE"
  unset SHOAL_SHELL_DIRECTIVE
  if [ -n "$shoal_destination" ] && [ ! -d "$shoal_destination" ]; then
    shoal_destination="$(command shoal shell recover -- "$shoal_destination" 2>/dev/null)" || return 0
  fi
  [ -z "$shoal_destination" ] || builtin cd -- "$shoal_destination"
}

_shoal_recover_directory() {
  local shoal_status=$? shoal_recovery
  _shoal_enter_tab_workspace || :
  if [ -z "${SHOAL_SCOPE_TOKEN+x}" ] && { [ ! -d "$PWD" ] || ! builtin pwd -P >/dev/null 2>&1; }; then
    shoal_recovery="$(command shoal shell recover -- "$PWD" 2>/dev/null)" &&
      builtin cd -- "$shoal_recovery"
  fi
  return "$shoal_status"
}

_shoal_refresh_prompt() {
  if [ -n "${ZSH_VERSION-}" ]; then
    zle reset-prompt 2>/dev/null || :
  fi
}

shoal() {
  local shoal_cd_file shoal_destination shoal_exit=0
  shoal_cd_file="$(mktemp "${TMPDIR:-/tmp}/shoal-cd.XXXXXXXX")" || return 1
  SHOAL_SHELL_DIRECTIVE="$shoal_cd_file" command shoal "$@" || shoal_exit=$?
  IFS= read -r shoal_destination < "$shoal_cd_file" || :
  command rm -f -- "$shoal_cd_file"
  if [ -n "$shoal_destination" ]; then
    if [ ! -d "$shoal_destination" ]; then
      shoal_destination="$(command shoal shell recover -- "$shoal_destination")" || return "$?"
    fi
    builtin cd -- "$shoal_destination" || return 1
    _shoal_refresh_prompt
  fi
  _shoal_recover_directory || :
  return "$shoal_exit"
}

if [ -n "${ZSH_VERSION-}" ]; then
  typeset -ga precmd_functions
  if (( ! ${precmd_functions[(Ie)_shoal_recover_directory]} )); then
    precmd_functions=(_shoal_recover_directory "${precmd_functions[@]}")
  fi
  if ! typeset -f compdef >/dev/null; then
    autoload -Uz compinit
    compinit
  fi
  source <(command shoal shell completions zsh)
elif [ -n "${BASH_VERSION-}" ]; then
  if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a "* ]]; then
    case " ${PROMPT_COMMAND[*]-} " in
      *" _shoal_recover_directory "*) ;;
      *) PROMPT_COMMAND=(_shoal_recover_directory "${PROMPT_COMMAND[@]}") ;;
    esac
  else
    case "${PROMPT_COMMAND-}" in
      _shoal_recover_directory|"_shoal_recover_directory;"*) ;;
      *) PROMPT_COMMAND="_shoal_recover_directory${PROMPT_COMMAND:+; $PROMPT_COMMAND}" ;;
    esac
  fi
  eval "$(command shoal shell completions bash)"
fi
"#;

/// Cleanup may already have released the workspace record. Recover using only
/// the shell's last path, without needing a daemon or a usable current
/// directory, for a process that does not `inherit_scope`.
pub fn recovery_directory(path: &Path, inherits_scope: bool) -> Result<PathBuf> {
    ensure!(!inherits_scope, "a scoped process's shell never moves");
    ensure!(path.is_absolute(), "recovery path must be absolute");
    let destination = path
        .ancestors()
        .find(|ancestor| ancestor.is_dir())
        .context("no surviving parent directory")?;
    let text = destination.to_str().context("recovery path is not UTF-8")?;
    ensure!(
        !text.contains(['\n', '\r']),
        "shell navigation does not support newlines in paths"
    );
    Ok(destination.to_owned())
}

pub fn completions(shell: clap_complete::Shell) -> Result<String> {
    let mut script = Vec::new();
    let adapter = super::completion::SHELLS
        .completer(&shell.to_string())
        .context("unsupported completion shell")?;
    let executable = crate::service::executable(None)?;
    adapter.write_registration(
        crate::env::COMPLETE,
        "shoal",
        "shoal",
        executable
            .to_str()
            .context("executable path is not UTF-8")?,
        &mut script,
    )?;
    let mut script = String::from_utf8(script).context("completion script is not UTF-8")?;
    if shell == clap_complete::Shell::Zsh {
        // clap emits targets before options. fzf-tab otherwise alphabetizes them
        // again, putting every --flag ahead of the targets.
        script.push_str("\nzstyle ':completion:*:shoal:*' sort false\n");
    }
    Ok(script)
}

/// Ask the calling shell to enter `path`, whatever the output format,
/// warning a user on a terminal whose shell lacks the integration it needs.
pub fn navigate(ctx: &CliContext, path: &Path) -> Result<()> {
    if !shoal_workers::hosting::enter_directory(&ctx.paths, path, &ctx.env)? {
        not_integrated(ctx.json);
    }
    Ok(())
}

pub fn not_integrated(json: bool) {
    if CliContext::is_interactive(json) {
        eprintln!(
            "{} shell integration is not loaded; run `{INIT_COMMAND}` to enable directory changes",
            Palette::stderr(json).paint(Style::Warning, "warning:")
        );
    }
}

#[cfg(test)]
mod tests;
