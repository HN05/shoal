//! The push gate's Git: the URL rewrites that send an agent's pushes to
//! `git-remote-shoal`, the push gate's remote helper, and the Git commands
//! that helper runs without them, so they reach the real remote. See
//! `docs/design/permissions.md`.
use std::{ffi::OsStr, io, path::Path, process::Stdio};

use anyhow::{Context, Result};
use shoal_refs::CommitId;
use tokio::process::Command;

/// The transport the rewritten URLs name: Git runs `git-remote-shoal` for
/// a URL that starts with it.
const TRANSPORT: &str = "shoal::";

/// The section of the settings that rewrite URLs to [`TRANSPORT`].
const PREFIX: &str = "url.shoal::";

/// The Git settings that send pushes to the hosts of the remotes of the
/// repository at `worktree` through `git-remote-shoal`, as `(key, value)`.
pub async fn rewrites(worktree: &Path) -> Result<Vec<(String, String)>> {
    rewrites_of(&super::remote_urls(worktree).await?)
}

/// Settings that send pushes to `urls` through the helper. A remote's URL
/// is rewritten for pushes only, both whole and by its host, so a push to
/// another repository there, such as a remote added later, reaches the
/// helper too. An explicit push URL ignores push rewrites, so it is
/// rewritten for every use, which Git applies to every URL that starts with
/// it. That fails for a fetch URL: the helper only pushes, so the agent does
/// not start.
fn rewrites_of(urls: &super::RemoteUrls) -> Result<Vec<(String, String)>> {
    for url in &urls.push {
        if let Some(fetch) = urls
            .fetch
            .iter()
            .find(|fetch| fetch.starts_with(url.as_str()))
        {
            anyhow::bail!(
                "the push URL {url} would also rewrite fetches from {fetch}, so Shoal cannot gate pushes to it; change or remove that pushurl, or give the agent a push permission of \"direct\""
            );
        }
    }
    let hosts: Vec<String> = urls
        .fetch
        .iter()
        .flat_map(|url| host_prefixes(url))
        .collect();
    let mut gated: Vec<String> = Vec::new();
    let competing = competing_prefixes(&urls.push_rewrites, &hosts);
    for prefix in urls.fetch.iter().chain(&hosts).chain(&competing) {
        if !gated.contains(prefix) {
            gated.push(prefix.clone());
        }
    }
    let fetched =
        (gated.into_iter()).map(|prefix| (format!("{PREFIX}{prefix}.pushInsteadOf"), prefix));
    let pushed = urls
        .push
        .iter()
        .map(|url| (format!("{PREFIX}{url}.insteadOf"), url.clone()));
    Ok(fetched.chain(pushed).collect())
}

/// Prefixes that take the configured push rewrites' place for URLs on one
/// of `hosts`. Git takes the longest prefix a URL starts with, and the
/// first configured of equally long ones, which the configuration's own
/// are. Each configured prefix one character longer, for every printable
/// ASCII character, is longer, so every URL longer than it reaches the
/// helper unchanged. The configured rewrite then applies once, when the
/// helper pushes without Shoal's rewrites.
fn competing_prefixes(rewrites: &[(String, String)], hosts: &[String]) -> Vec<String> {
    let competing = (rewrites.iter()).filter(|(base, prefix)| {
        !base.starts_with(TRANSPORT) && hosts.iter().any(|host| prefix.starts_with(host.as_str()))
    });
    competing
        .flat_map(|(_, prefix)| {
            (b'!'..=b'~').map(move |next| format!("{prefix}{}", char::from(next)))
        })
        .collect()
}

/// What the URL of every repository on the host of `url` starts with: its
/// own scheme and authority, or its `user@host:`, and the host's HTTPS and
/// SSH forms that forges serve, which may repeat it. A URL that names no
/// host, such as a path, stands for itself alone.
fn host_prefixes(url: &str) -> Vec<String> {
    let (own, authority) = match url.split_once("://") {
        Some(("file", _)) => return vec![url.to_owned()],
        Some((scheme, rest)) => {
            let authority = rest.split('/').next().unwrap_or_default();
            (format!("{scheme}://{authority}/"), authority)
        }
        None => match url.split_once(':') {
            Some((authority, _)) if !authority.contains('/') => {
                (format!("{authority}:"), authority)
            }
            _ => return vec![url.to_owned()],
        },
    };
    let host = authority.rsplit('@').next().unwrap_or_default();
    let name = match host.strip_prefix('[') {
        Some(_) => host.split_inclusive(']').next().unwrap_or(host),
        None => host.split(':').next().unwrap_or(host),
    };
    if name.is_empty() {
        return vec![url.to_owned()];
    }
    vec![
        own,
        format!("https://{name}/"),
        format!("ssh://git@{name}/"),
        format!("git@{name}:"),
    ]
}

/// Remove the rewrites from the Git settings `command` passes on, for a
/// push Shoal already authorized or the helper runs itself.
pub fn strip(command: &mut Command) {
    super::config_env::retain(command, |(key, _)| !is_rewrite(key));
}

/// Whether the Git setting `key` is one of the rewrites; Git compares the
/// section and variable names without case.
pub fn is_rewrite(key: &OsStr) -> bool {
    let key = key.to_string_lossy();
    let Some(rest) = key
        .get(..PREFIX.len())
        .filter(|start| start.eq_ignore_ascii_case(PREFIX))
        .map(|_| &key[PREFIX.len()..])
    else {
        return false;
    };
    let variable = rest.rsplit_once('.').map(|(_, variable)| variable);
    variable.is_some_and(|variable| {
        variable.eq_ignore_ascii_case("pushInsteadOf") || variable.eq_ignore_ascii_case("insteadOf")
    })
}

/// The refs where a push to `url` goes, as `git ls-remote` prints them.
/// `ls-remote` applies fetch rewrites only. A push applies a matching push
/// rewrite instead, and no fetch rewrite after it, so the listing does too.
pub async fn list_remote(url: &str) -> Result<String> {
    let config = output(&["config", "--null", "--list"]).await?;
    let rewrites = super::RemoteUrls::listed(&config).push_rewrites;
    let listing = match push_destination(&rewrites, url) {
        Some(destination) => listing_unrewritten(&destination),
        None => git(&["ls-remote", "--", url]),
    };
    (super::bounded(listing).output().await).context("list the remote's refs")
}

/// `ls-remote` at `url` past the fetch rewrites: a rule that maps all of
/// `url` to itself is longer than any other prefix it starts with.
fn listing_unrewritten(url: &str) -> Command {
    let mut listing = git(&["ls-remote", "--", url]);
    super::config_env::add(&mut listing, &format!("url.{url}.insteadOf"), url);
    listing
}

/// `url` as the push rewrites `rewrites`, `(base, prefix)` in configuration
/// order, rewrite it: by the longest prefix it starts with, and of equally
/// long ones by the base Git meets first, since Git gathers each base's
/// prefixes at the place it first appears. `None` when no prefix matches.
fn push_destination(rewrites: &[(String, String)], url: &str) -> Option<String> {
    let mut bases: Vec<&str> = Vec::new();
    for (base, _) in rewrites {
        if !bases.contains(&base.as_str()) {
            bases.push(base);
        }
    }
    let mut best: Option<(&str, &str)> = None;
    for base in bases {
        for (_, prefix) in rewrites.iter().filter(|(known, _)| known == base) {
            let longer = best.is_none_or(|(_, known)| prefix.len() > known.len());
            if url.starts_with(prefix.as_str()) && longer {
                best = Some((base, prefix));
            }
        }
    }
    best.map(|(base, prefix)| format!("{base}{}", &url[prefix.len()..]))
}

/// The object `rev` names.
pub async fn resolve(rev: &str) -> Result<CommitId> {
    let object = output(&["rev-parse", "--verify", "--end-of-options", rev])
        .await
        .with_context(|| format!("resolve {rev}"))?;
    Ok(object.trim().into())
}

/// Every push URL of `remote`.
pub async fn push_urls(remote: &str) -> Result<Vec<String>> {
    let urls = output(&["remote", "get-url", "--push", "--all", remote]).await?;
    Ok(urls.lines().map(str::to_owned).collect())
}

/// Push `refspecs` to `url` without the hooks Git already ran, and return
/// what `git push --porcelain` printed. `leases` pairs each destination ref
/// with the object `--force-with-lease` expects there. Git's progress and
/// errors reach the user on this process's stderr, and a push has no time
/// limit, since its time grows with what it sends.
pub async fn porcelain_push(
    url: &str,
    refspecs: &[String],
    leases: &[(&str, &str)],
) -> io::Result<String> {
    let output = git(&super::porcelain_push_args(url, refspecs, leases))
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .await?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

async fn output(args: &[&str]) -> Result<String> {
    super::bounded(git(args)).output().await
}

/// Git in the repository Git runs the helper for, which the variables it
/// exports name, without the rewrites.
fn git(args: &[impl AsRef<OsStr>]) -> Command {
    let mut command = Command::new(super::PROGRAM);
    command.args(args);
    strip(&mut command);
    command
}

#[cfg(test)]
mod tests;
