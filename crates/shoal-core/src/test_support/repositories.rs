use std::{
    fs,
    path::{Path, PathBuf},
};

use super::git;

mod in_process;
#[cfg(test)]
mod tests;

const AUTHOR: [(&str, &str); 2] = [
    ("user.name", "Shoal Test"),
    ("user.email", "shoal@example.invalid"),
];

pub fn git_with_identity(repo: &Path, args: &[&str]) -> String {
    let options = AUTHOR.map(|(name, value)| format!("{name}={value}"));
    let identity = options.iter().flat_map(|option| ["-c", option.as_str()]);
    git(
        repo,
        &identity.chain(args.iter().copied()).collect::<Vec<_>>(),
    )
}

pub fn commit(repo: &Path, file: &str) {
    commit_as(repo, file, file);
}

/// Commit `file` under `subject`. Separate work on one file needs subjects
/// of its own: commits that share their author, second, subject and lines
/// count as one commit copied by a rebase.
pub fn commit_as(repo: &Path, file: &str, subject: &str) {
    if !in_process::commit(repo, &[file], subject, identity()) {
        git(repo, &["add", "--", file]);
        git_with_identity(repo, &["commit", "-m", subject]);
    }
}

fn identity() -> [&'static str; 2] {
    AUTHOR.map(|(_, value)| value)
}

/// The entries go in one write rather than a `git config` each, since tests
/// create many repositories. A value must read as written, without quotes,
/// backslashes or comment characters.
pub fn set_config(repo: &Path, entries: &[(&str, &str)]) {
    use std::io::Write;
    let mut text = String::new();
    for (name, value) in entries {
        assert!(
            !value.contains(['"', '\\', '#', ';', '\n']),
            "{name} = {value}"
        );
        let (section, key) = name.rsplit_once('.').unwrap();
        text.push_str(&format!("[{section}]\n\t{key} = {value}\n"));
    }
    let config = repo.join(".git/config");
    let mut file = fs::OpenOptions::new().append(true).open(config).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

pub fn repository(root: &Path, name: &str) -> PathBuf {
    repository_with(root, name, &[("tracked", "initial\n")])
}

/// Git's maintenance runs detached and may still write under `.git` once the
/// command has returned, while a test reads or removes the repository.
const NO_AUTO_MAINTENANCE: (&str, &str) = ("maintenance.auto", "false");

pub fn repository_with(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let repo = configured_repository(root, name, in_process::init);
    for (name, contents) in files {
        fs::write(repo.join(name), contents).unwrap();
    }
    let names: Vec<_> = files.iter().map(|(name, _)| *name).collect();
    assert!(in_process::commit(&repo, &names, "initial", identity()));
    repo
}

/// Git reads a reftable and gix does not, so Git builds it.
pub fn reftable_repository(root: &Path, name: &str) -> PathBuf {
    let repo = configured_repository(root, name, |repo| {
        git(repo, &["init", "-b", "main", "--ref-format=reftable"]);
    });
    fs::write(repo.join("tracked"), "initial\n").unwrap();
    git(&repo, &["add", "tracked"]);
    git(&repo, &["commit", "-m", "initial"]);
    repo
}

fn configured_repository(root: &Path, name: &str, init: impl FnOnce(&Path)) -> PathBuf {
    let repo = root.join(name);
    fs::create_dir(&repo).unwrap();
    let repo = fs::canonicalize(repo).unwrap();
    init(&repo);
    set_config(&repo, &[AUTHOR[0], AUTHOR[1], NO_AUTO_MAINTENANCE]);
    repo
}
