//! Standard output carries only Git's remote helper protocol.
use shoal_protocol::reach::Question;
use std::collections::BTreeMap;

use std::io::{BufRead as _, Write as _};

use anyhow::{Context as _, Result, bail};

use crate::{
    caller::Caller,
    client::approvals,
    client::connection::CommandPaths,
    env::Environment,
    git::push_gate as git,
    scoping::Scoping,
    workspace_context::{self, ScopeOrder},
};
use shoal_protocol::{
    approvals::PushSpecification, links::PushOutcome, space_names::SpaceSelector,
};

/// Git waits for each reply before it writes again, so reading and writing
/// block.
pub async fn serve(caller: Caller<'_>, remote: String, url: String) -> Result<i32> {
    let paths = caller.paths;
    let mut lines = std::io::stdin().lock().lines();
    let mut stdout = std::io::stdout().lock();
    let mut session = Session {
        env: caller.env.clone(),
        remote,
        url,
        listed: BTreeMap::new(),
        leases: BTreeMap::new(),
        pushes: Vec::new(),
    };
    while let Some(line) = lines.next().transpose()? {
        let Some(reply) = session.answer(paths, &line).await? else {
            return Ok(0);
        };
        stdout.write_all(reply.as_bytes())?;
        stdout.flush()?;
    }
    Ok(0)
}

struct Session {
    env: Environment,
    remote: String,
    url: String,
    listed: BTreeMap<String, String>,
    /// Ref → expected object, empty when the ref must not exist.
    leases: BTreeMap<String, String>,
    pushes: Vec<String>,
}

impl Session {
    /// `None` once Git is done.
    async fn answer(&mut self, paths: &CommandPaths, line: &str) -> Result<Option<String>> {
        Ok(Some(match line {
            "capabilities" => "push\noption\n\n".to_owned(),
            "list" | "list for-push" => self.list().await?,
            "" if self.pushes.is_empty() => return Ok(None),
            "" => self.push(paths).await,
            _ => {
                if let Some(option) = line.strip_prefix("option ") {
                    self.option(option).to_owned()
                } else if let Some(refspec) = line.strip_prefix("push ") {
                    self.pushes.push(refspec.to_owned());
                    String::new()
                } else {
                    bail!("unexpected request from Git: {line}")
                }
            }
        }))
    }

    async fn list(&mut self) -> Result<String> {
        let listed = git::list_remote(&self.url, &self.env).await?;
        let mut reply = String::new();
        for line in listed.lines() {
            let Some((object, name)) = line.split_once('\t') else {
                continue;
            };
            if name.ends_with("^{}") {
                continue;
            }
            reply.push_str(&format!("{object} {name}\n"));
            self.listed.insert(name.to_owned(), object.to_owned());
        }
        reply.push('\n');
        Ok(reply)
    }

    /// Others, such as a dry run, are refused, and Git stops before pushing.
    fn option(&mut self, option: &str) -> &'static str {
        let (name, value) = option.split_once(' ').unwrap_or((option, ""));
        match name {
            "verbosity" | "progress" | "force" => "ok\n",
            "cas" => {
                let (name, expected) = value.split_once(':').unwrap_or((value, ""));
                // Git sends the null object ID when the ref must not exist.
                let expected = match expected.bytes().all(|byte| byte == b'0') {
                    true => "",
                    false => expected,
                };
                self.leases.insert(name.to_owned(), expected.to_owned());
                "ok\n"
            }
            _ => "unsupported\n",
        }
    }

    async fn push(&mut self, paths: &CommandPaths) -> String {
        let refspecs = std::mem::take(&mut self.pushes);
        let mut direct = Vec::new();
        let mut reply = String::new();
        let workspace = workspace(paths, &self.env).await;
        for refspec in refspecs {
            let destination = destination(&refspec).to_owned();
            let outcome = match &workspace {
                Ok(workspace) => self.request(paths, workspace, &refspec).await,
                Err(error) => Err(anyhow::anyhow!("{error:#}")),
            };
            match outcome {
                Ok(PushOutcome::Direct) => direct.push(refspec),
                Ok(PushOutcome::Proposed(proposed)) => {
                    let id = proposed.proposed.number.approval();
                    eprintln!(
                        "Push of {destination} proposed for approval {id}: the user decides whether Shoal pushes it, and the decision arrives as a message."
                    );
                    reply.push_str(&format!("error {destination} waits for approval {id}\n"));
                }
                Err(error) => reply.push_str(&format!(
                    "error {destination} {}\n",
                    one_line(&format!("{error:#}"))
                )),
            }
        }
        if !direct.is_empty() {
            reply.push_str(&self.push_directly(&direct).await);
        }
        reply.push('\n');
        reply
    }

    async fn request(
        &self,
        paths: &CommandPaths,
        workspace: &SpaceSelector,
        refspec: &str,
    ) -> Result<PushOutcome> {
        let push = self.specification(refspec).await?;
        approvals::request_push(paths, workspace.clone(), push).await
    }

    /// For a forced push or a deletion, the specification also names the remote
    /// commit it replaces.
    async fn specification(&self, refspec: &str) -> Result<PushSpecification> {
        let forced = refspec.starts_with('+');
        let (source, destination) = refspec
            .trim_start_matches('+')
            .split_once(':')
            .with_context(|| format!("Git sent a push without a destination: {refspec}"))?;
        let commit = match source {
            "" => None,
            source => Some(git::resolve(source, &self.env).await?),
        };
        // A forced push or deletion replaces only what the remote had; an
        // empty expectation keeps a missing ref missing.
        let replaces = match self.leases.get(destination) {
            Some(expected) => Some(expected.clone()),
            None if forced || commit.is_none() => {
                Some(self.listed.get(destination).cloned().unwrap_or_default())
            }
            None => None,
        };
        Ok(PushSpecification {
            remote: self.remote.clone(),
            url: self.one_of_several_urls().await,
            destination: destination.to_owned(),
            commit,
            replaces,
            // A local branch the push publishes, which the daemon binds the
            // request to when it is the workspace's.
            source: git::source_branch(source, &self.env).await,
            agent: None,
        })
    }

    /// Git runs the helper for each push URL, so approval must push to this one
    /// only. A remote given by URL, or one Git cannot read, has its own.
    async fn one_of_several_urls(&self) -> Option<String> {
        let urls = git::push_urls(&self.remote, &self.env).await.ok()?;
        (urls.len() > 1).then(|| self.url.clone())
    }

    /// Pushes without the rewrites, and without the hooks Git already ran.
    async fn push_directly(&self, refspecs: &[String]) -> String {
        let leases: Vec<_> = refspecs
            .iter()
            .map(|refspec| destination(refspec))
            .filter_map(|destination| {
                let expected = self.leases.get(destination)?;
                Some((destination, expected.as_str()))
            })
            .collect();
        let porcelain = match git::porcelain_push(&self.url, (refspecs, &leases), &self.env).await {
            Ok(porcelain) => porcelain,
            Err(error) => {
                let message = one_line(&format!("git push could not run: {error}"));
                return refspecs
                    .iter()
                    .map(|refspec| format!("error {} {message}\n", destination(refspec)))
                    .collect();
            }
        };
        statuses(refspecs, &porcelain)
    }
}

/// `ok`, or `error` with Git's reason.
fn statuses(refspecs: &[String], porcelain: &str) -> String {
    let mut reported = BTreeMap::new();
    for line in porcelain.lines() {
        let mut fields = line.split('\t');
        let (Some(flag), Some(refs), summary) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some((_, destination)) = refs.split_once(':') else {
            continue;
        };
        let status = match flag {
            "!" => format!("error {destination} {}", summary.unwrap_or("rejected")),
            _ => format!("ok {destination}"),
        };
        reported.insert(destination.to_owned(), status);
    }
    refspecs
        .iter()
        .map(|refspec| {
            let destination = destination(refspec);
            let status = reported
                .remove(destination)
                .unwrap_or_else(|| format!("error {destination} git push failed"));
            format!("{status}\n")
        })
        .collect()
}

fn destination(refspec: &str) -> &str {
    refspec
        .split_once(':')
        .map_or(refspec, |(_, destination)| destination)
}

/// A status reason must fit on one line.
fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The one Git runs in, else the caller's own, which a workspace's scope lists
/// first.
async fn workspace(paths: &CommandPaths, env: &Environment) -> Result<SpaceSelector> {
    let workspaces = crate::client::spaces::list(paths, Question::Control)
        .await?
        .into_workspaces();
    let scoping = Scoping::of_workspace(env, paths.is_scoped());
    let workspace = workspace_context::current(&workspaces, ScopeOrder::AfterDirectory, scoping)?
        .context("the push comes from no workspace")?;
    Ok(SpaceSelector::id(&workspace.id))
}

#[cfg(test)]
mod tests;
