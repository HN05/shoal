//! A repository's remotes, their URLs and the upstreams of its branches,
//! read from its configuration in this process where the
//! [`reader`](super::reader) reads the repository, else by Git.
use std::path::Path;

use anyhow::{Context, Result};
use shoal_refs::BranchName;

use super::{reader, run};

/// The names of the repository's remotes, sorted as `git remote` lists them.
pub async fn remote_names(repo: &Path) -> Result<Vec<String>> {
    let in_process = |repo: &gix::Repository| {
        let config = repo.config_snapshot();
        let sections = config
            .plumbing()
            .sections_by_name("remote")
            .into_iter()
            .flatten();
        let mut names: Vec<String> = sections
            .filter(defines_something)
            .filter_map(|section| {
                section
                    .header()
                    .subsection_name()
                    .map(|name| name.to_string())
            })
            .collect();
        names.sort();
        names.dedup();
        Ok(names)
    };
    let git = async |repo: &Path| {
        let listing = run(repo, &["remote"]).await?;
        Ok(listing.lines().map(str::to_owned).collect())
    };
    reader::read(repo, in_process, git).await
}

/// The URLs the repository's remotes name, as configured, before any
/// rewriting, and the push rewrites its configuration sets.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RemoteUrls {
    /// Each `remote.<name>.url`, which pushes use unless a push URL is set.
    pub(crate) fetch: Vec<String>,
    /// Each `remote.<name>.pushurl`.
    pub(crate) push: Vec<String>,
    /// Each `url.<base>.pushInsteadOf` as `(base, prefix)`.
    pub(crate) push_rewrites: Vec<(String, String)>,
}

impl RemoteUrls {
    /// Add the value of `remote.<name>.<variable>` once, unless empty.
    fn add(&mut self, variable: &str, value: &str) {
        let list = match variable.to_ascii_lowercase().as_str() {
            "url" => &mut self.fetch,
            "pushurl" => &mut self.push,
            _ => return,
        };
        if !value.is_empty() && !list.iter().any(|url| url == value) {
            list.push(value.to_owned());
        }
    }

    /// Add the value of `url.<base>.<variable>` when it is a push rewrite.
    fn add_rewrite(&mut self, base: &str, variable: &str, prefix: &str) {
        if variable.eq_ignore_ascii_case("pushInsteadOf") && !prefix.is_empty() {
            (self.push_rewrites).push((base.to_owned(), prefix.to_owned()));
        }
    }
}

pub(crate) async fn remote_urls(repo: &Path) -> Result<RemoteUrls> {
    let in_process = |repo: &gix::Repository| {
        let config = repo.config_snapshot();
        let mut urls = RemoteUrls::default();
        let sections = config.plumbing().sections_by_name("remote");
        for section in sections.into_iter().flatten() {
            for variable in ["url", "pushurl"] {
                for value in section.values(variable) {
                    urls.add(variable, &value.to_string());
                }
            }
        }
        for section in config
            .plumbing()
            .sections_by_name("url")
            .into_iter()
            .flatten()
        {
            let Some(base) = section.header().subsection_name() else {
                continue;
            };
            for value in section.values("pushInsteadOf") {
                urls.add_rewrite(&base.to_string(), "pushInsteadOf", &value.to_string());
            }
        }
        Ok(urls)
    };
    reader::read(repo, in_process, remote_urls_from_git).await
}

async fn remote_urls_from_git(repo: &Path) -> Result<RemoteUrls> {
    let listed = run(repo, &["config", "--null", "--list"]).await?;
    Ok(RemoteUrls::listed(&listed))
}

impl RemoteUrls {
    /// Those `git config --null --list` printed as `listed`.
    pub(crate) fn listed(listed: &str) -> Self {
        let mut urls = Self::default();
        for entry in listed.split('\0') {
            let Some((key, value)) = entry.split_once('\n') else {
                continue;
            };
            if let Some((_, variable)) = key
                .strip_prefix("remote.")
                .and_then(|rest| rest.rsplit_once('.'))
            {
                urls.add(variable, value);
            }
            if let Some((base, variable)) = key
                .strip_prefix("url.")
                .and_then(|rest| rest.rsplit_once('.'))
            {
                urls.add_rewrite(base, variable, value);
            }
        }
        urls
    }
}

pub async fn remote_url(repo: &Path, remote: &str) -> Result<String> {
    configured_remote_url(repo, remote)
        .await?
        .with_context(|| format!("No such remote '{remote}'"))
}

/// Git's exit status for a remote the repository does not configure.
const NO_SUCH_REMOTE: i32 = 2;

/// The URL `git remote get-url` gives for the remote `remote`, with
/// `url.<base>.insteadOf` applied, or `None` when the repository has no
/// such remote.
pub async fn configured_remote_url(repo: &Path, remote: &str) -> Result<Option<String>> {
    let name = remote.to_owned();
    let in_process = move |repo: &gix::Repository| Ok(fetch_url(repo, &name));
    let git = async |repo: &Path| {
        let mut command = super::command(repo);
        command.args(["remote", "get-url", remote]);
        let url = super::output_unless(command, NO_SUCH_REMOTE).await?;
        Ok(url.map(|url| url.trim().to_owned()))
    };
    reader::read(repo, in_process, git).await
}

/// The fetch URL of the remote `name` in `repo`'s configuration: its first
/// `url`, or its name where it has none, as Git takes it, rewritten; `None`
/// unless the repository's own config has a section for the remote that
/// sets a key, as `git remote get-url` requires, whatever other files
/// define.
fn fetch_url(repo: &gix::Repository, name: &str) -> Option<String> {
    let config = repo.config_snapshot();
    let file = config.plumbing();
    let sections: Vec<_> = (file.sections_by_name("remote").into_iter().flatten())
        .filter(|section| {
            section
                .header()
                .subsection_name()
                .is_some_and(|sub| sub == name)
        })
        .collect();
    let in_repository = |section: &&gix::config::file::SectionRef<'_>| {
        use gix::config::Source;
        let local = matches!(section.meta().source, Source::Local | Source::Worktree);
        local && defines_something(section)
    };
    if !sections.iter().any(|section| in_repository(&section)) {
        return None;
    }
    let urls = sections.iter().flat_map(|section| section.values("url"));
    let url = urls.map(|url| url.to_string()).next();
    Some(rewritten(file, &url.unwrap_or_else(|| name.to_owned())))
}

/// Whether the remote section `section` sets a key: Git ignores one that
/// only names a remote.
fn defines_something(section: &gix::config::file::SectionRef<'_>) -> bool {
    section.value_names().next().is_some()
}

/// `url` with the longest `url.<base>.insteadOf` prefix it starts with
/// replaced by that base, as Git rewrites a fetch URL. Of equally long
/// prefixes, that of the base configured first wins, wherever the prefix
/// itself appears, since Git gathers each base's prefixes together.
fn rewritten(config: &gix::config::File, url: &str) -> String {
    let mut best: Option<(usize, String)> = None;
    for (base, prefixes) in rewrites(config) {
        for prefix in prefixes {
            let longer = best
                .as_ref()
                .is_none_or(|(length, _)| prefix.len() > *length);
            if url.starts_with(&prefix) && longer {
                best = Some((prefix.len(), format!("{base}{}", &url[prefix.len()..])));
            }
        }
    }
    best.map_or_else(|| url.to_owned(), |(_, url)| url)
}

/// Each `url.<base>` of `config` with its `insteadOf` prefixes, in the order
/// Git meets each base's first such prefix: a section with none, such as
/// one with only `pushInsteadOf`, places nothing.
fn rewrites(config: &gix::config::File) -> Vec<(String, Vec<String>)> {
    let mut rewrites: Vec<(String, Vec<String>)> = Vec::new();
    for section in config.sections_by_name("url").into_iter().flatten() {
        let Some(base) = section.header().subsection_name() else {
            continue;
        };
        let base = base.to_string();
        let prefixes: Vec<String> = (section.values("insteadOf").into_iter())
            .map(|prefix| prefix.to_string())
            .collect();
        if prefixes.is_empty() {
            continue;
        }
        match rewrites.iter_mut().find(|(known, _)| *known == base) {
            Some((_, known)) => known.extend(prefixes),
            None => rewrites.push((base, prefixes)),
        }
    }
    rewrites
}

/// The URLs a push to the remote `remote` goes to, each of which Git
/// pushes to: its `remote.<name>.pushurl` values, else its URLs, with Git's
/// `pushInsteadOf` and `insteadOf` rewrites applied.
pub async fn remote_push_urls(repo: &Path, remote: &str) -> Result<Vec<String>> {
    let mut command = super::command(repo);
    command.args(["remote", "get-url", "--push", "--all", remote]);
    let urls = super::output_unless(command, NO_SUCH_REMOTE).await?;
    let urls = urls.with_context(|| format!("No such remote '{remote}'"))?;
    Ok(urls.lines().map(str::to_owned).collect())
}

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
    let refspecs = config_values(repo, &format!("remote.{remote}.push")).await?;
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
pub(crate) fn qualified_push_refspec(refspec: &str) -> String {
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
pub(crate) async fn push_refspecs_of(
    repo: &Path,
    branch: &BranchName,
) -> Result<Vec<(String, String)>> {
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

/// Where a fetch from `remote` stores its ref `reference`, as the first of
/// its fetch refspecs that fetches it maps it; `None` where none does.
pub(crate) async fn fetched_into(
    repo: &Path,
    remote: &str,
    reference: &str,
) -> Result<Option<String>> {
    let refspecs = config_values(repo, &format!("remote.{remote}.fetch")).await?;
    Ok((refspecs.iter()).find_map(|refspec| mapped(refspec, reference)))
}

/// Git's exit status for a key `git config --get-all` finds unset.
const UNSET: i32 = 1;

/// Every value of `key` in the repository's configuration, in the order
/// Git reads them.
pub(crate) async fn config_values(repo: &Path, key: &str) -> Result<Vec<String>> {
    let owned = key.to_owned();
    let in_process = move |repo: &gix::Repository| {
        let config = repo.config_snapshot();
        let values = config
            .plumbing()
            .strings(owned.as_str())
            .unwrap_or_default();
        Ok(values.iter().map(|value| value.to_string()).collect())
    };
    let git = async |repo: &Path| {
        let mut command = super::command(repo);
        command.args(["config", "--get-all", key]);
        let values = super::output_unless(command, UNSET).await?;
        Ok(values.map_or_else(Vec::new, |values| {
            values.lines().map(str::to_owned).collect()
        }))
    };
    reader::read(repo, in_process, git).await
}

/// What a local branch's configuration says it tracks.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Upstream {
    /// `branch.<name>.remote`: a remote's name, or `.` for a local branch.
    pub(crate) remote: String,
    /// `branch.<name>.merge`: the full name of the branch on that remote.
    pub(crate) merge: String,
    /// The ref that tracks it here, as the remote's fetch refspecs map it,
    /// or the local branch itself; empty when none does.
    pub(crate) tracking: String,
}

/// The upstream of the local branch `reference`, a full name, as `git
/// for-each-ref`'s `upstream` fields show it, each empty where it is not
/// configured; `None` when the branch does not exist.
pub(crate) async fn upstream(repo: &Path, reference: &str) -> Result<Option<Upstream>> {
    let owned = reference.to_owned();
    let in_process = move |repo: &gix::Repository| {
        if !super::refs::exists_in_process(repo, &owned)? {
            return Ok(None);
        }
        let branch = super::strip_local(&owned).unwrap_or(&owned);
        Ok(Some(upstream_in_process(&repo.config_snapshot(), branch)))
    };
    let git = async |repo: &Path| upstream_from_git(repo, reference).await;
    reader::read(repo, in_process, git).await
}

/// The [`Upstream`] `config` gives the local branch `branch`: all empty, as
/// Git reports it, where no ref here tracks the branch it names.
fn upstream_in_process(config: &gix::config::Snapshot<'_>, branch: &str) -> Upstream {
    let file = config.plumbing();
    let remote = file.string(format!("branch.{branch}.remote").as_str());
    let merge = file.strings(format!("branch.{branch}.merge").as_str());
    let remote = remote.map(|remote| remote.to_string()).unwrap_or_default();
    let merge = merge.and_then(|merge| merge.first().map(|merge| merge.to_string()));
    let merge = merge.unwrap_or_default();
    match tracking_ref(file, &remote, &merge) {
        Some(tracking) => Upstream {
            remote,
            merge,
            tracking,
        },
        None => Upstream::default(),
    }
}

/// The ref that tracks the branch `merge` of the remote `remote` here: the
/// branch itself for a local upstream (`.`), else where a fetch refspec of
/// the remote stores it; `None` where neither does.
fn tracking_ref(file: &gix::config::File, remote: &str, merge: &str) -> Option<String> {
    match remote {
        _ if merge.is_empty() => None,
        "" => None,
        "." => Some(merge.to_owned()),
        remote => {
            let refspecs = file.strings(format!("remote.{remote}.fetch").as_str());
            let refspecs = refspecs.unwrap_or_default();
            refspecs
                .iter()
                .find_map(|refspec| mapped(&refspec.to_string(), merge))
        }
    }
}

/// Where the fetch refspec `refspec` stores the remote ref `name`, if it
/// fetches it: its destination, with a `*` standing for what the source's
/// `*` matched.
fn mapped(refspec: &str, name: &str) -> Option<String> {
    let (source, destination) = refspec.trim_start_matches('+').split_once(':')?;
    if refspec.starts_with('^') || destination.is_empty() {
        return None;
    }
    match source.split_once('*') {
        None => (source == name).then(|| destination.to_owned()),
        Some((prefix, suffix)) => {
            let matched = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
            Some(destination.replacen('*', matched, 1))
        }
    }
}

async fn upstream_from_git(repo: &Path, reference: &str) -> Result<Option<Upstream>> {
    let format =
        "--format=%(refname)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream)";
    let listed = run(repo, &["for-each-ref", format, reference]).await?;
    // The pattern also matches branches nested under the name.
    Ok(listed.lines().find_map(|line| {
        let mut fields = line.split('\0');
        (fields.next()? == reference).then(|| Upstream {
            remote: fields.next().unwrap_or_default().to_owned(),
            merge: fields.next().unwrap_or_default().to_owned(),
            tracking: fields.next().unwrap_or_default().to_owned(),
        })
    }))
}

#[cfg(test)]
mod tests;
