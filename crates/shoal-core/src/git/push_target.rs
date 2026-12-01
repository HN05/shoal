//! Where a branch pushes, as plain `git push` sends it, and the push
//! refspecs in config that decide it, which a branch rename moves.
use std::path::Path;

use anyhow::Result;
use shoal_refs::BranchName;

use super::remotes::{UNSET, mapped};

/// The remote a push of `branch` goes to: `branch.<name>.pushRemote`, else
/// `remote.pushDefault`, else `origin`.
pub async fn push_remote(repo: &Path, branch: &BranchName) -> Result<String> {
    for key in [
        format!("branch.{branch}.pushRemote"),
        "remote.pushDefault".into(),
    ] {
        if let Some(value) = super::config_value(repo, &key).await? {
            return Ok(value);
        }
    }
    Ok("origin".into())
}

/// Where plain `git push` sends a local branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTarget {
    /// The remote [`push_remote`] names.
    pub remote: String,
    /// The branch there: the one the remote's push refspecs map the local
    /// branch to, else one of the same name.
    pub branch: BranchName,
}

/// Where a push of `branch` goes, as plain `git push` sends it from `repo`,
/// whose checked-out branch a `HEAD` source names. A push refspec that maps
/// the branch outside `refs/heads/` is left out.
pub async fn push_target(repo: &Path, branch: &BranchName) -> Result<PushTarget> {
    let remote = push_remote(repo, branch).await?;
    let source = super::local_ref(branch);
    let head = super::checked_out_branch(repo).await?;
    let refspecs = super::config_values(repo, &format!("remote.{remote}.push")).await?;
    let mapped = (refspecs.iter())
        .map(|refspec| qualified_push_refspec(refspec))
        .map(|refspec| match (refspec.split_once("HEAD:"), &head) {
            (Some((force @ ("" | "+"), destination)), Some(head)) => {
                format!("{force}{}:{destination}", super::local_ref(head))
            }
            _ => refspec,
        })
        .filter_map(|refspec| mapped(&refspec, &source))
        .find_map(|destination| super::strip_local(&destination).map(BranchName::from));
    Ok(PushTarget {
        remote,
        branch: mapped.unwrap_or_else(|| branch.clone()),
    })
}

/// `refspec`, a push refspec, with a short source or destination read as a
/// branch, as Git reads a branch's: `topic:review` as
/// `refs/heads/topic:refs/heads/review`, and `topic`, which pushes it under
/// its own name, as `refs/heads/topic:refs/heads/topic`.
fn qualified_push_refspec(refspec: &str) -> String {
    let (force, rest) = match refspec.strip_prefix('+') {
        Some(rest) => ("+", rest),
        None => ("", refspec),
    };
    let (source, destination) = match rest.split_once(':') {
        Some(pair) => pair,
        None if rest == "HEAD" => return refspec.to_owned(),
        None => (rest, rest),
    };
    let full = |name: &str| match name {
        "" | "HEAD" => name.to_owned(),
        name if name.starts_with("refs/") => name.to_owned(),
        name => super::local_ref(&BranchName::from(name)),
    };
    format!("{force}{}:{}", full(source), full(destination))
}

/// Each remote's push refspec in the repository's own config whose source
/// is the local `branch`, as its key and value as configured. One in an
/// included or global file is the user's, which Shoal leaves alone.
async fn push_refspecs_of(repo: &Path, branch: &BranchName) -> Result<Vec<(String, String)>> {
    let mut command = super::command(repo);
    let pattern = r"^remote\..*\.push$";
    command.args(["config", "--local", "--null", "--get-regexp", pattern]);
    let listed = super::output_unless(command, UNSET)
        .await?
        .unwrap_or_default();
    let source = super::local_ref(branch);
    Ok((listed.split('\0'))
        .filter_map(|entry| entry.split_once('\n'))
        .filter(|(_, refspec)| {
            let qualified = qualified_push_refspec(refspec);
            qualified
                .trim_start_matches('+')
                .split_once(':')
                .map(|(from, _)| from)
                == Some(&source)
        })
        .map(|(key, refspec)| (key.to_owned(), refspec.to_owned()))
        .collect())
}

/// Leave each push refspec that maps `dropped` mapping `kept` instead, as a
/// rename between them ends, whichever way it went. Running it again
/// changes nothing.
pub async fn settle_push_refspecs(
    repo: &Path,
    kept: &BranchName,
    dropped: &BranchName,
) -> Result<()> {
    add_push_refspecs(repo, dropped, kept).await?;
    for (key, refspec) in push_refspecs_of(repo, dropped).await? {
        let args = [
            "config",
            "--local",
            "--fixed-value",
            "--unset-all",
            &key,
            &refspec,
        ];
        super::run_isolated(repo, &args).await?;
    }
    Ok(())
}

/// Map `to` wherever a push refspec maps `from` and none maps `to` yet.
pub(crate) async fn add_push_refspecs(
    repo: &Path,
    from: &BranchName,
    to: &BranchName,
) -> Result<()> {
    let present: Vec<(String, String)> = (push_refspecs_of(repo, to).await?.into_iter())
        .map(|(key, refspec)| (key, qualified_push_refspec(&refspec)))
        .collect();
    for (key, refspec) in push_refspecs_of(repo, from).await? {
        let qualified = qualified_push_refspec(&refspec);
        let moved = qualified.replacen(&super::local_ref(from), &super::local_ref(to), 1);
        if !present.contains(&(key.clone(), moved.clone())) {
            super::run_isolated(repo, &["config", "--local", "--add", &key, &moved]).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
