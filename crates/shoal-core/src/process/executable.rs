use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use crate::{
    env::{self, Environment},
    fsutil::{FileIdentity, executables::is_executable},
};

#[derive(Debug, Clone)]
pub struct Invoked {
    pub(crate) path: PathBuf,
    pub(crate) identity: Option<FileIdentity>,
}

impl Invoked {
    pub fn at(path: PathBuf) -> Self {
        let identity = FileIdentity::of(&path).ok();
        Self { path, identity }
    }

    /// What this process was started through, which it hands to the program it
    /// replaces itself with.
    #[cfg(target_os = "macos")]
    pub(crate) fn current() -> io::Result<Self> {
        match inherited() {
            Some(invoked) => Ok(invoked.clone()),
            None => Ok(Self::at(invoked_executable()?)),
        }
    }

    /// What the process this one replaced handed it. A process started straight
    /// from a release copy, as by a daemon whose installed file an update
    /// replaced, takes the installation instead. It has no identity for the
    /// file there, which is no longer the one that the copy was made from.
    fn handed(env: &Environment, running: Option<&Path>) -> Option<Self> {
        match env.var_os(env::RELEASE_INVOKED) {
            Some(path) => Some(Self {
                path: path.into(),
                identity: (env.var(env::RELEASE_INVOKED_IDENTITY))
                    .and_then(|identity| serde_json::from_str(identity).ok()),
            }),
            None => Some(Self {
                path: crate::releases::installation(running?)?,
                identity: None,
            }),
        }
    }

    /// Whether the file at the path is still the one there at the time; not
    /// once an upgrade replaced or removed it.
    pub(crate) fn unchanged(&self) -> bool {
        self.identity
            .is_some_and(|identity| FileIdentity::of(&self.path).is_ok_and(|now| now == identity))
    }

    /// The variables that hand this path to the program this process
    /// replaces itself with.
    pub(crate) fn handover(&self) -> io::Result<Vec<(&'static str, OsString)>> {
        let mut variables = vec![(env::RELEASE_INVOKED, self.path.clone().into_os_string())];
        if let Some(identity) = self.identity {
            variables.push((
                env::RELEASE_INVOKED_IDENTITY,
                serde_json::to_string(&identity)?.into(),
            ));
        }
        Ok(variables)
    }
}

struct Started {
    handed: Option<Invoked>,
    search_path: std::ffi::OsString,
}

static INHERITED: OnceLock<Started> = OnceLock::new();

pub(crate) fn take_inherited(env: &Environment) {
    let handed = Invoked::handed(env, running_executable().ok().as_deref());
    let search_path = env.path().to_owned();
    let _ = INHERITED.set(Started {
        handed,
        search_path,
    });
}

pub(crate) fn inherited() -> Option<&'static Invoked> {
    INHERITED.get()?.handed.as_ref()
}

/// The absolute path this process was started through. Unlike `current_exe`
/// on Linux, it keeps an installation symlink instead of resolving into a
/// versioned directory, so a later run of it reaches an upgraded binary.
/// Once that path names another binary, it is the file this process runs.
/// A process started from a release copy was started through the path the
/// process it replaced handed it, while the file there is the one it was then.
pub(crate) fn invoked_executable() -> io::Result<PathBuf> {
    if let Some(invoked) = inherited() {
        return match invoked.unchanged() {
            true => Ok(invoked.path.clone()),
            false => running_executable(),
        };
    }
    let search_path = INHERITED
        .get()
        .map(|started| started.search_path.as_os_str());
    Ok(invoked_path(
        std::env::args_os().next(),
        search_path.unwrap_or_default(),
        &std::env::current_dir()?,
        running_executable()?,
    ))
}

/// The file this process runs. macOS's `current_exe` is the path as
/// started, so it would follow a replaced symlink too; the kernel's path for
/// the image does not.
pub(crate) fn running_executable() -> io::Result<PathBuf> {
    let path = match super::identity::executable(std::process::id()) {
        Some(path) => path,
        None => std::env::current_exe()?,
    };
    still_there(path)
}

/// `path`, the file this process runs, unless an update removed or replaced
/// it, which leaves Linux naming it `<path> (deleted)`: nothing could run it.
fn still_there(path: PathBuf) -> io::Result<PathBuf> {
    match path.try_exists()? {
        true => Ok(path),
        false => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "the shoal executable this process runs, {}, is gone: an update replaced or removed it, and this process runs the installed release only once it restarts",
                path.display()
            ),
        )),
    }
}

// Trust argv[0] only while it names the running binary.
fn invoked_path(
    arg: Option<std::ffi::OsString>,
    search_path: &OsStr,
    cwd: &Path,
    current: PathBuf,
) -> PathBuf {
    // A relative argv[0] or PATH entry names a file in the current directory.
    let invoked = arg.map(PathBuf::from).and_then(|arg| {
        if arg.components().count() > 1 {
            Some(cwd.join(arg))
        } else {
            std::env::split_paths(search_path)
                .map(|directory| cwd.join(directory).join(&arg))
                .find(|path| is_executable(path).unwrap_or(false))
        }
    });
    match invoked {
        Some(path) if same_file(&path, &current) => path,
        _ => current,
    }
}

fn same_file(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (fs::metadata(left), fs::metadata(right)) {
        (Ok(left), Ok(right)) => (left.dev(), left.ino()) == (right.dev(), right.ino()),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
