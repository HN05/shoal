//! The Git variables of this process's environment: those that point Git
//! at a repository, which no process Shoal starts inherits, what reads of a
//! repository through gix depend on, and the system config file of the Git
//! on `PATH`, which a process hands down so its children need not ask Git
//! again. See `docs/design/git.md`.
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{LazyLock, OnceLock},
};

use super::Environment;

pub mod gate;

/// Git's program, which this module asks for its system config file.
const PROGRAM: &str = "git";

/// The variables that point Git at a repository or its parts, which a Git
/// hook or `git rebase --exec` exports for the repository it runs in: those
/// Git clears itself to work in another repository (`git rev-parse
/// --local-env-vars`), except command-scope configuration, which Shoal's Git
/// keeps.
pub const REPOSITORY_ENV: [&str; 12] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_GRAFT_FILE",
    "GIT_SHALLOW_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
];

/// Where `search_path` finds Git, for the checks that it is installed.
pub fn find(search_path: &OsStr) -> Option<PathBuf> {
    crate::fsutil::executables::find_executable(OsStr::new(PROGRAM), search_path)
}

/// Variables that change where Git finds a repository or how it reads one
/// in ways gix does not follow: the [`REPOSITORY_ENV`] that Shoal's
/// Git commands drop and gix would read, those Git reads and gix leaves
/// out, such as the `-c` settings Git passes on to hooks and aliases or the
/// one file `git config` reads under `GIT_CONFIG`, and
/// the ref namespace, which gix applies to every ref it reads and Git only
/// to what it serves a fetch or push.
const DIVERGING_ENV: &[&str] = &[
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_NAMESPACE",
];

/// What reads through gix depend on of the environment this process
/// inherited, which gix reads itself.
struct Inherited {
    /// Whether it sets a variable through which gix would read a repository
    /// otherwise than Git.
    diverges: bool,
    /// Whether gix reads the system config file [`system_config`] names.
    system_config_applies: bool,
    /// `PATH`, which finds the Git Shoal's commands run.
    search_path: OsString,
    /// [`system_config`]'s answer a parent handed down, as
    /// [`HANDED_DOWN_SYSTEM_CONFIG`] holds it.
    handed_down: Option<String>,
    /// Whether this process hands [`system_config`]'s answer down to the
    /// processes it starts.
    hands_down: bool,
}

/// What reads through gix depend on of the environment, kept at startup.
static INHERITED: OnceLock<Inherited> = OnceLock::new();

/// Keep what reads through gix depend on of `env`, the environment this
/// process inherited. A process that `hands_down` gives the processes it
/// starts [`system_config`]'s answer through [`system_config_variable`].
pub fn keep_environment(env: &Environment, hands_down: bool) {
    let no_system = env.var_os("GIT_CONFIG_NOSYSTEM").map(ToOwned::to_owned);
    let _ = INHERITED.set(Inherited {
        diverges: environment_diverges(env),
        system_config_applies: !env.is_set("GIT_CONFIG_SYSTEM")
            && !disables_system_config(no_system),
        search_path: env.path().to_owned(),
        handed_down: env.var(HANDED_DOWN_SYSTEM_CONFIG).map(ToOwned::to_owned),
        hands_down,
    });
}

/// What [`keep_environment`] kept, or an environment without variables of
/// Git's in a process that kept none.
fn inherited() -> &'static Inherited {
    static NONE: Inherited = Inherited {
        diverges: false,
        system_config_applies: true,
        search_path: OsString::new(),
        handed_down: None,
        hands_down: false,
    };
    INHERITED.get().unwrap_or(&NONE)
}

/// Whether `GIT_CONFIG_NOSYSTEM` at `no_system` keeps Git from reading any
/// system config file: where it is true.
pub fn disables_system_config(no_system: Option<std::ffi::OsString>) -> bool {
    no_system
        .and_then(|value| gix::config::Boolean::try_from(value).ok())
        .is_some_and(|value| value.0)
}

/// The variable through which a process hands [`system_config`]'s answer
/// down to the processes it starts, as `<git>\n<file>`: the Git executable
/// on `PATH` that named it, then the file.
pub const HANDED_DOWN_SYSTEM_CONFIG: &str = "SHOAL_GIT_SYSTEM_CONFIG";

/// The system config file of the Git on `PATH`, the one Shoal's Git
/// commands run, as `git var GIT_CONFIG_SYSTEM` names it: `/etc/gitconfig`
/// for most, a file under its prefix for one such as Homebrew's, which
/// reads no other. Once per process, taken from the parent where it handed
/// down that Git's answer, else asked; `None` where that Git cannot say,
/// which leaves gix its own default.
pub fn system_config() -> Option<&'static Path> {
    static SYSTEM: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
        handed_down_system_config(git_on_path().as_deref()).or_else(ask_system_config)
    });
    SYSTEM.as_deref()
}

/// The Git executable `PATH` finds, which Shoal's Git commands run,
/// canonical: a relative `PATH` entry finds another Git in another
/// directory.
pub fn git_on_path() -> Option<PathBuf> {
    let found = find(&inherited().search_path)?;
    std::fs::canonicalize(found).ok()
}

fn handed_down_system_config(git: Option<&Path>) -> Option<PathBuf> {
    let value = inherited().handed_down.as_deref()?;
    let (named_by, file) = value.split_once('\n')?;
    (git == Some(Path::new(named_by)) && !file.is_empty()).then(|| PathBuf::from(file))
}

/// The system config file of the Git `search_path` finds: the one
/// [`system_config`] names where that is the Git on this process's `PATH`,
/// else that Git's answer, asked now.
pub fn system_config_of_git_on(search_path: &OsStr) -> Option<PathBuf> {
    let git = std::fs::canonicalize(find(search_path)?).ok()?;
    if git_on_path().as_ref() == Some(&git) {
        return system_config().map(Path::to_owned);
    }
    ask_system_config_of(&git)
}

fn ask_system_config() -> Option<PathBuf> {
    ask_system_config_of(Path::new(PROGRAM))
}

fn ask_system_config_of(git: &Path) -> Option<PathBuf> {
    let mut command = std::process::Command::new(git);
    // Not `hand_down`, which passes on this very answer.
    super::without_own(&mut command);
    command
        .args(["--no-optional-locks", "var", "GIT_CONFIG_SYSTEM"])
        .env_remove("GIT_CONFIG_SYSTEM")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    let output = command
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let path = String::from_utf8(output.stdout).ok()?;
    let path = path.trim_end_matches('\n');
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// The variable through which this process hands [`system_config`]'s
/// answer down to the processes it starts, with its value, where it hands
/// that down: they take it instead of asking while `PATH` finds the same
/// Git. Nothing is handed down where gix reads no such file, as where
/// `GIT_CONFIG_SYSTEM` names the file instead.
pub fn system_config_variable() -> Option<(&'static str, OsString)> {
    let inherited = inherited();
    (inherited.hands_down && inherited.system_config_applies).then(handed_down_value)?
}

/// [`HANDED_DOWN_SYSTEM_CONFIG`] with the value that hands
/// [`system_config`]'s answer down.
pub fn handed_down_value() -> Option<(&'static str, OsString)> {
    let (Some(git), Some(file)) = (git_on_path(), system_config()) else {
        return None;
    };
    let (Some(git), Some(file)) = (git.to_str(), file.to_str()) else {
        return None;
    };
    (!git.contains('\n')).then(|| (HANDED_DOWN_SYSTEM_CONFIG, format!("{git}\n{file}").into()))
}

/// Variables that name config files, which Git, run as `git -C <path>`,
/// resolves from `path` where relative, and gix from this process's working
/// directory.
const CONFIG_FILE_ENV: &[&str] = &["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"];

/// Whether `env` sets a variable through which gix would read a repository
/// otherwise than Shoal's Git commands do.
fn environment_diverges(env: &Environment) -> bool {
    let set = (REPOSITORY_ENV.iter().chain(DIVERGING_ENV)).any(|name| env.is_set(name));
    let relative = (CONFIG_FILE_ENV.iter())
        .any(|name| (env.var_os(name)).is_some_and(|path| Path::new(path).is_relative()));
    set || relative
}

/// Whether the inherited environment sets a variable through which gix
/// would read a repository otherwise than Git, so reads must run Git.
pub fn diverges() -> bool {
    inherited().diverges
}

/// The system config file Git reads, where it reads one and its Git can
/// name it.
pub fn read_system_config() -> Option<&'static Path> {
    inherited()
        .system_config_applies
        .then(system_config)
        .flatten()
}

#[cfg(test)]
mod tests;
