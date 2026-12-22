//! The generated files, and how they differ from the working tree's.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
};

use imara_diff::{Algorithm, BasicLineDiffPrinter, Diff, InternedInput, UnifiedDiffConfig};

/// Where Python keeps compiled modules beside their sources.
const PYTHON_CACHE: &str = "__pycache__";

/// The command that regenerates the files, which every report names.
pub const REGENERATE: &str = "shoal run generate";

/// Each generated file's text by its path below the repository's root, and
/// the directories that hold generated files only.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Generated {
    files: BTreeMap<PathBuf, String>,
    directories: BTreeSet<PathBuf>,
}

impl Generated {
    pub fn insert(&mut self, path: impl Into<PathBuf>, text: String) {
        self.files.insert(path.into(), text);
    }

    /// Claim `directory`: a file there that no generator produces is
    /// unexpected.
    pub fn own(&mut self, directory: impl Into<PathBuf>) {
        self.directories.insert(directory.into());
    }

    /// The paths whose text differs between `self` and `other`, a second
    /// run of the same generation.
    pub fn nondeterministic(&self, other: &Self) -> Vec<PathBuf> {
        let paths: BTreeSet<&PathBuf> = self.files.keys().chain(other.files.keys()).collect();
        (paths.into_iter())
            .filter(|path| self.files.get(*path) != other.files.get(*path))
            .map(|path| (*path).clone())
            .collect()
    }
}

/// How the working tree differs from the generated files.
#[derive(Debug, PartialEq, Eq)]
pub enum Difference {
    Stale {
        path: PathBuf,
        committed: String,
    },
    Missing {
        path: PathBuf,
    },
    /// A file in a generated directory that no generator produces.
    Unexpected {
        path: PathBuf,
    },
}

impl Difference {
    pub fn path(&self) -> &Path {
        match self {
            Self::Stale { path, .. } | Self::Missing { path } | Self::Unexpected { path } => path,
        }
    }
}

/// What regenerating changes below `root`, which this reads without
/// changing anything.
pub fn compare(root: &Path, generated: &Generated) -> io::Result<Vec<Difference>> {
    let mut differences = Vec::new();
    for (path, text) in &generated.files {
        match fs::read(root.join(path)) {
            Ok(committed) if committed == text.as_bytes() => {}
            Ok(committed) => differences.push(Difference::Stale {
                path: path.clone(),
                committed: String::from_utf8_lossy(&committed).into_owned(),
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                differences.push(Difference::Missing { path: path.clone() });
            }
            Err(error) => return Err(error),
        }
    }
    for directory in &generated.directories {
        for path in files_below(root, directory)? {
            if !generated.files.contains_key(&path) {
                differences.push(Difference::Unexpected { path });
            }
        }
    }
    Ok(differences)
}

/// Every file below `directory`, by its path below `root`; none when the
/// directory does not exist yet.
fn files_below(root: &Path, directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = match fs::read_dir(root.join(&directory)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let path = directory.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                if entry.file_name() != PYTHON_CACHE {
                    pending.push(path);
                }
            } else {
                files.push(path);
            }
        }
    }
    Ok(files)
}

/// Bring the working tree below `root` to the generated files, changing
/// only what `differences`, from [`compare`], names.
pub fn apply(root: &Path, generated: &Generated, differences: &[Difference]) -> io::Result<()> {
    for difference in differences {
        let path = root.join(difference.path());
        match difference {
            Difference::Stale { path: relative, .. } | Difference::Missing { path: relative } => {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, &generated.files[relative])?;
            }
            Difference::Unexpected { .. } => fs::remove_file(&path)?,
        }
    }
    Ok(())
}

/// What a check prints for `differences`: each one, a stale file with its
/// diff from the committed text to the generated one.
pub fn report(generated: &Generated, differences: &[Difference]) -> String {
    let mut report = String::new();
    for difference in differences {
        let path = difference.path().display();
        match difference {
            Difference::Stale {
                path: relative,
                committed,
            } => {
                let _ = writeln!(report, "{path} is stale:");
                report.push_str(&unified_diff(
                    relative,
                    committed,
                    &generated.files[relative],
                ));
            }
            Difference::Missing { .. } => {
                let _ = writeln!(report, "{path} is missing");
            }
            Difference::Unexpected { .. } => {
                let _ = writeln!(
                    report,
                    "{path} is in a generated directory, but nothing generates it"
                );
            }
        }
    }
    let _ = writeln!(report, "Run `{REGENERATE}` and commit the files it writes.");
    report
}

fn unified_diff(path: &Path, before: &str, after: &str) -> String {
    let input = InternedInput::new(before, after);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    let printer = BasicLineDiffPrinter(&input.interner);
    let hunks = diff.unified_diff(&printer, UnifiedDiffConfig::default(), &input);
    let path = path.display();
    format!("--- a/{path}\n+++ b/{path}\n{hunks}")
}

#[cfg(test)]
mod tests;
