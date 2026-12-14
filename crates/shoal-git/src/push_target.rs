use std::path::Path;

use anyhow::Result;
use shoal_refs::BranchName;

use super::remotes::{UNSET, mapped};

pub async fn push_remote(repo: &Path, branch: &BranchName) -> Result<String> {
    Ok(push_override(repo, branch)
        .await?
        .unwrap_or_else(|| "origin".into()))
}

pub async fn workspace_push_remotes(repo: &Path, branch: &BranchName) -> Result<Vec<String>> {
    if let Some(remote) = push_override(repo, branch).await? {
        return Ok(vec![remote]);
    }
    let mut remotes = vec![String::from("origin")];
    if let Some(remote) = git_default_remote(repo, branch).await?
        && remote != "origin"
    {
        remotes.push(remote);
    }
    Ok(remotes)
}

async fn git_default_remote(repo: &Path, branch: &BranchName) -> Result<Option<String>> {
    if let Some(remote) = super::config_value(repo, &format!("branch.{branch}.remote")).await? {
        return Ok(Some(remote));
    }
    Ok(match super::remote_names(repo).await?.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    })
}

async fn push_override(repo: &Path, branch: &BranchName) -> Result<Option<String>> {
    for key in [
        format!("branch.{branch}.pushRemote"),
        "remote.pushDefault".into(),
    ] {
        if let Some(value) = super::config_value(repo, &key).await? {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTarget {
    pub remote: String,
    pub branch: BranchName,
}

pub async fn push_target(repo: &Path, branch: &BranchName) -> Result<PushTarget> {
    let remote = push_remote(repo, branch).await?;
    let mapped = mapped_push_branches(repo, &remote, branch).await?;
    Ok(PushTarget {
        remote,
        branch: mapped.into_iter().next().unwrap_or_else(|| branch.clone()),
    })
}

pub async fn workspace_push_branches(
    repo: &Path,
    remote: &str,
    branch: &BranchName,
) -> Result<Vec<BranchName>> {
    let mut branches = mapped_push_branches(repo, remote, branch).await?;
    if branches.is_empty() {
        branches.push(branch.clone());
        if let Some(upstream) = implicit_push_upstream(repo, remote, branch).await? {
            branches.push(upstream);
        }
    }
    Ok(branches)
}

async fn implicit_push_upstream(
    repo: &Path,
    remote: &str,
    branch: &BranchName,
) -> Result<Option<BranchName>> {
    let Some(mode) = super::config_value(repo, "push.default").await? else {
        return Ok(None);
    };
    if !matches!(mode.to_ascii_lowercase().as_str(), "upstream" | "tracking")
        || git_default_remote(repo, branch)
            .await?
            .as_deref()
            .unwrap_or("origin")
            != remote
        || !super::config_values(repo, &format!("remote.{remote}.push"))
            .await?
            .is_empty()
    {
        return Ok(None);
    }
    let merges = super::config_values(repo, &format!("branch.{branch}.merge")).await?;
    Ok(match merges.as_slice() {
        [reference] => super::strip_local(reference).map(BranchName::from),
        _ => None,
    })
}

async fn mapped_push_branches(
    repo: &Path,
    remote: &str,
    branch: &BranchName,
) -> Result<Vec<BranchName>> {
    let source = super::local_ref(branch);
    let head = super::checked_out_branch(repo).await?;
    let refspecs = super::config_values(repo, &format!("remote.{remote}.push")).await?;
    let mut destinations: Vec<_> = (refspecs.iter())
        .map(|refspec| qualified_push_refspec(refspec))
        .map(|refspec| match (refspec.split_once("HEAD:"), &head) {
            (Some((force @ ("" | "+"), destination)), Some(head)) => {
                format!("{force}{}:{destination}", super::local_ref(head))
            }
            _ => refspec,
        })
        .filter_map(|refspec| mapped(&refspec, &source))
        .filter_map(|destination| super::strip_local(&destination).map(BranchName::from))
        .collect();
    let same_name = refspecs.iter().any(|spec| match spec.as_str() {
        ":" | "+:" => true,
        "HEAD" | "+HEAD" => head.as_ref() == Some(branch),
        _ => false,
    });
    if same_name && !destinations.contains(branch) {
        destinations.push(branch.clone());
    }
    Ok(destinations)
}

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
