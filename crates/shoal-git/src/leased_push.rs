//! Updating remote refs as an account, only while each holds the commit the
//! caller read: Git sends that commit with the update, and the forge refuses
//! the whole push once one ref holds another. The push inherits no
//! configuration or `.netrc`, which could send it elsewhere or as someone
//! else. See `docs/design/forge.md`.
use std::{
    collections::HashMap,
    io,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use shoal_forge_types::transport::account::GitLogin;
use shoal_refs::{BranchName, CommitId};
use tokio::process::Command;

use crate::{fsutil::off_runtime, subprocess};

/// For the commands that only touch the scratch directory, which take
/// milliseconds.
const LOCAL_TIMEOUT: Duration = Duration::from_secs(60);

/// How long the cache gets to stop before it is asked again.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// A change to a remote ref, a full name such as `refs/heads/main`, where
/// `None` stands for an absent ref: an `expected` of `None` creates the ref,
/// and a `new` of `None` deletes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefUpdate {
    pub reference: String,
    pub expected: Option<CommitId>,
    pub new: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// Every ref holds its new commit, or is absent after a deletion. Git
    /// leaves a ref that already held its new commit as it was, whatever
    /// its expected commit, so this proves nothing about that ref's
    /// expected commit.
    Updated,
    /// These refs no longer held their expected commits, and the forge
    /// changed no ref of the push.
    Moved(Vec<String>),
    /// The forge refused these refs for reasons of its own, such as a
    /// protected branch, each named after its ref, and changed no ref of
    /// the push.
    Refused(Vec<String>),
}

/// Pushes `updates` to `url` as `login` in one atomic push, sending the
/// objects of `repo` that the new commits need.
pub async fn update_at(
    url: &str,
    repo: &Path,
    updates: &[RefUpdate],
    login: &GitLogin,
    env: &crate::env::Environment,
) -> Result<UpdateOutcome> {
    push(url, Some(repo), updates, login, env).await
}

pub async fn delete_at(
    url: &str,
    branch: &BranchName,
    (head, login): (&CommitId, &GitLogin),
    env: &crate::env::Environment,
) -> Result<()> {
    let update = RefUpdate {
        reference: crate::local_ref(branch),
        expected: Some(head.clone()),
        new: None,
    };
    match push(url, None, &[update], login, env).await? {
        UpdateOutcome::Updated => Ok(()),
        UpdateOutcome::Moved(_) => {
            bail!("branch {branch} moved from {head} since it was checked; list the branches again")
        }
        UpdateOutcome::Refused(refused) => bail!("the forge kept {}", refused.join("; ")),
    }
}

async fn push(
    url: &str,
    objects: Option<&Path>,
    updates: &[RefUpdate],
    login: &GitLogin,
    env: &crate::env::Environment,
) -> Result<UpdateOutcome> {
    for update in updates {
        ensure!(
            update.reference.starts_with("refs/"),
            "{} is not a full ref name",
            update.reference
        );
    }
    let format = (updates.iter())
        .find_map(|update| update.new.as_ref().or(update.expected.as_ref()))
        .map(object_format)
        .context("the push names no commit")?;
    let scratch = Scratch::create(url, format, env).await?;
    let outcome = scratch.outcome(objects, login, updates).await;
    let closed = scratch.close().await;
    let outcome = outcome?;
    closed?;
    Ok(outcome)
}

/// Only this user reads its directory, as the credential cache requires of
/// its socket's.
struct Scratch {
    directory: tempfile::TempDir,
    inherited: crate::env::Environment,
    url: String,
    scheme: String,
    host: String,
}

impl Scratch {
    async fn create(
        url: &str,
        object_format: &str,
        inherited: &crate::env::Environment,
    ) -> Result<Self> {
        let (scheme, host) = scheme_and_host(url)?;
        let scratch = Self {
            directory: private_directory().await?,
            inherited: inherited.clone(),
            url: url.to_owned(),
            scheme: scheme.to_owned(),
            host: host.to_owned(),
        };
        scratch.init(object_format).await?;
        Ok(scratch)
    }

    async fn init(&self, object_format: &str) -> Result<()> {
        let format = format!("--object-format={object_format}");
        let repository = self.repository();
        let repository = repository.to_string_lossy();
        let mut init = self.unconfigured(self.directory.path());
        init.args(["init", "--quiet", "--bare", &format, &repository]);
        local(init).output().await?;
        Ok(())
    }

    /// Git reports a ref that moved while the forge updated the refs as a
    /// rejection, so a refusal counts only while each ref still holds its
    /// expected commit.
    async fn outcome(
        &self,
        objects: Option<&Path>,
        login: &GitLogin,
        updates: &[RefUpdate],
    ) -> Result<UpdateOutcome> {
        let pushed = self.update(objects, login, updates).await?;
        let refused = match concluded(pushed, updates)? {
            UpdateOutcome::Refused(refused) => refused,
            outcome => return Ok(outcome),
        };
        let held = self.remote_refs(updates).await?;
        let moved: Vec<String> = (updates.iter())
            .filter(|update| held.get(&update.reference) != update.expected.as_ref())
            .map(|update| update.reference.clone())
            .collect();
        Ok(match moved.is_empty() {
            true => UpdateOutcome::Refused(refused),
            false => UpdateOutcome::Moved(moved),
        })
    }

    /// The commit each ref of `updates` holds on the remote now.
    async fn remote_refs(&self, updates: &[RefUpdate]) -> Result<HashMap<String, CommitId>> {
        let mut list = self.git();
        list.args(["ls-remote", "--", &self.url]);
        list.args(updates.iter().map(|update| &update.reference));
        let listed = crate::bounded(list).output().await?;
        // A pattern also matches longer names that end in it.
        let held = (listed.lines())
            .filter_map(|line| line.split_once('\t'))
            .filter(|(_, name)| (updates.iter()).any(|update| update.reference == *name))
            .map(|(commit, name)| (name.to_owned(), CommitId::from(commit)))
            .collect();
        Ok(held)
    }

    async fn update(
        &self,
        objects: Option<&Path>,
        login: &GitLogin,
        updates: &[RefUpdate],
    ) -> Result<io::Result<Output>> {
        if let Some(repo) = objects {
            self.borrow_objects(repo).await?;
        }
        self.cache(login).await?;
        Ok(self.push(updates).await)
    }

    /// Git reads `repo`'s objects through the scratch repository's
    /// alternates, so the push sends them without copying them first.
    async fn borrow_objects(&self, repo: &Path) -> Result<()> {
        let objects = crate::common_dir(repo).await?.join("objects");
        let alternates = self.repository().join("objects/info/alternates");
        let line = format!("{}\n", objects.display());
        off_runtime::run(move || Ok(std::fs::write(alternates, line)?))
            .await
            .context("point the push at the repository's objects")
    }

    async fn cache(&self, login: &GitLogin) -> Result<()> {
        let mut approve = self.git();
        approve.args(["credential", "approve"]);
        let request = format!(
            "protocol={}\nhost={}\nusername={}\npassword={}\n\n",
            self.scheme, self.host, login.username, login.password
        );
        let approved = (local(approve).input(request).checked().await)
            .context("hand the login to Git's credential cache")?;
        // Git reports a cache that failed to start without failing.
        ensure!(
            approved.stderr.is_empty(),
            "Git's credential cache did not take the login: {}",
            subprocess::diagnostic(&approved.stderr)
        );
        Ok(())
    }

    async fn push(&self, updates: &[RefUpdate]) -> io::Result<Output> {
        let refspecs: Vec<String> = (updates.iter())
            .map(|update| format!("{}:{}", text(&update.new), update.reference))
            .collect();
        let leases: Vec<(&str, &str)> = (updates.iter())
            .map(|update| (update.reference.as_str(), text(&update.expected)))
            .collect();
        // Git refuses `--atomic` when the forge does not offer it, and one ref
        // needs no atomicity.
        let atomic: &[&str] = if updates.len() > 1 {
            &["--atomic"]
        } else {
            &[]
        };
        // A forced (`+`) refspec would override its lease.
        let args = crate::porcelain_push_args(&self.url, &refspecs, &leases, atomic);
        let mut push = self.git();
        push.args(args);
        crate::bounded(push).capture().await
    }

    async fn close(self) -> Result<()> {
        // macOS can lose the end of the request, as `git` explains. The cache
        // then sees it once the client that sent it is killed.
        let stopped = match self.stop_cache(STOP_TIMEOUT).await {
            Ok(()) => Ok(()),
            Err(_) => self.stop_cache(LOCAL_TIMEOUT).await,
        };
        off_runtime::run(move || Ok(self.directory.close()?)).await?;
        stopped
    }

    async fn stop_cache(&self, limit: Duration) -> Result<()> {
        let socket = self.socket();
        let mut exit = self.unconfigured(&self.repository());
        exit.arg("credential-cache").args([
            "--socket".as_ref(),
            socket.as_os_str(),
            "exit".as_ref(),
        ]);
        local(exit).timeout(limit).output().await.map(drop)
    }

    /// The cache reads a request up to a blank line or the end of the stream.
    /// Git sends no blank line, and macOS can lose the end when the client
    /// shuts its side down while the cache accepts the connection, which leaves
    /// both waiting. The helper therefore adds the blank line.
    fn git(&self) -> Command {
        let socket = self.socket();
        let socket = crate::shell::quote(&[socket.to_string_lossy()]);
        let helper = format!(
            "credential.{}://{}.helper=!f() {{ {{ cat; echo; }} | \
             git credential-cache --timeout 900 --socket {socket} \"$1\"; }}; f",
            self.scheme, self.host
        );
        let mut command = self.unconfigured(&self.repository());
        command
            .args(["-c", "credential.helper=", "-c", &helper])
            .args(["-c", "http.followRedirects=false"]);
        command
    }

    /// Configuration from the system, the user's files or inherited `GIT_`
    /// variables could send the push elsewhere, sign it in as someone else
    /// or log what it sends. The scratch home keeps out the user's `.netrc`,
    /// whose login libcurl would send first.
    fn unconfigured(&self, directory: &Path) -> Command {
        let mut command = crate::isolated_command(directory);
        for name in self.inherited.names() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", self.directory.path())
            .env_remove("SSH_ASKPASS");
        command
    }

    fn repository(&self) -> PathBuf {
        self.directory.path().join("repository")
    }

    fn socket(&self) -> PathBuf {
        self.directory.path().join("credentials")
    }
}

fn local(command: Command) -> subprocess::Run {
    crate::bounded(command).timeout(LOCAL_TIMEOUT)
}

/// A commit, or the empty name that stands for an absent ref in a refspec
/// or lease.
fn text(commit: &Option<CommitId>) -> &str {
    commit.as_ref().map_or("", CommitId::as_str)
}

fn scheme_and_host(url: &str) -> Result<(&str, &str)> {
    let (scheme, rest) = url
        .split_once("://")
        .context("the push URL names no scheme")?;
    Ok((scheme, rest.split('/').next().unwrap_or_default()))
}

async fn private_directory() -> Result<tempfile::TempDir> {
    off_runtime::run(|| {
        let private = std::fs::Permissions::from_mode(0o700);
        Ok(tempfile::Builder::new().permissions(private).tempdir()?)
    })
    .await
}

fn object_format(head: &CommitId) -> &'static str {
    match head.as_str().len() {
        64 => "sha256",
        _ => "sha1",
    }
}

fn concluded(pushed: io::Result<Output>, updates: &[RefUpdate]) -> Result<UpdateOutcome> {
    let porcelain = (pushed.as_ref().ok())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    let mut moved = Vec::new();
    let mut refused = Vec::new();
    for update in updates {
        let reference = &update.reference;
        match reported(&porcelain, reference) {
            Some(Report::Updated) => {}
            Some(Report::Moved) => moved.push(reference.clone()),
            Some(Report::Refused(reason)) => refused.push(format!("{reference}: {reason}")),
            None => {
                subprocess::checked_output("git push", pushed)?;
                bail!("git push did not report {reference}")
            }
        }
    }
    Ok(if !moved.is_empty() {
        UpdateOutcome::Moved(moved)
    } else if !refused.is_empty() {
        UpdateOutcome::Refused(refused)
    } else {
        UpdateOutcome::Updated
    })
}

#[derive(Debug, PartialEq)]
enum Report {
    Updated,
    Moved,
    Refused(String),
}

/// Reads the line of `git push --porcelain` for `destination`. Git reports
/// a lease on a ref that moved before it read the remote as stale, and the
/// other refs of the atomic push as rejected for it.
fn reported(porcelain: &str, destination: &str) -> Option<Report> {
    porcelain.lines().find_map(|line| {
        let mut fields = line.split('\t');
        let (flag, refs) = (fields.next()?, fields.next()?);
        if refs.rsplit_once(':')?.1 != destination {
            return None;
        }
        let summary = fields.next().unwrap_or_default();
        Some(match flag {
            " " | "+" | "-" | "*" | "=" => Report::Updated,
            _ if summary.contains("stale info") => Report::Moved,
            _ => Report::Refused(summary.to_owned()),
        })
    })
}

#[cfg(test)]
mod tests;
