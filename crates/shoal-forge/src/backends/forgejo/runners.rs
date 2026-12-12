use shoal_forge_types::{
    ForgeRepo,
    ci::runner::{JobRun, Trigger, WaitingJob},
    items::{link::LinkKind, reference::ItemRef},
    numbers::{JobId, RunId, RunnerId},
};
use std::{ffi::OsString, path::Path};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::Forgejo;
use crate::{
    ci::runner::{
        JobBackend, JobCache, JobCommand, JobContainers, JobLaunch, JobTaker, RegisteredRunner,
        Runners, file_url, registration,
    },
    transport::{
        account::Account,
        api::{Request, TransportRequests, encode},
    },
};

impl Runners for Forgejo {
    fn runner_program(&self) -> Result<&'static str> {
        Ok(PROGRAM)
    }

    fn runs_container_jobs(&self) -> bool {
        true
    }

    async fn waiting_jobs(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        labels: &[String],
    ) -> Result<Vec<WaitingJob>> {
        waiting_jobs(repo, account, labels).await
    }

    fn job_run(&self, repo: &ForgeRepo, value: &Value) -> Result<JobRun> {
        job_run(repo, value)
    }

    async fn register_runner(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        name: &str,
    ) -> Result<Option<RegisteredRunner>> {
        let value = repo.send(account, &register(repo, name)).await?;
        registered(&value).map(Some)
    }

    async fn job_command(
        &self,
        repo: &ForgeRepo,
        _account: &Account,
        launch: &JobLaunch<'_>,
    ) -> Result<JobCommand> {
        job_command(repo, launch)
    }

    async fn job_taker(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        job: &WaitingJob,
    ) -> Result<JobTaker> {
        taker::job_taker(repo, account, job).await
    }

    async fn cancel_runner_job(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        runner: Option<&RegisteredRunner>,
        job: JobId,
    ) -> Result<bool> {
        let runner = runner.context("Forgejo runs a job only on the repository's runner")?;
        protocol::cancel_job(repo, account, runner, job).await
    }
}

mod protocol;
mod taker;

const PROGRAM: &str = "forgejo-runner";

async fn waiting_jobs(
    repo: &ForgeRepo,
    account: &Account,
    labels: &[String],
) -> Result<Vec<WaitingJob>> {
    let read = Request::get(repo.repo_endpoint(&waiting_jobs_path(labels)));
    let listed = repo.send(account, &read).await?;
    listed
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|value| waiting_job(value).transpose())
        .collect()
}

fn waiting_jobs_path(labels: &[String]) -> String {
    format!(
        "actions/runners/jobs?labels={}",
        encode(&labels.join(","), false)
    )
}

fn waiting_job(value: &Value) -> Result<Option<WaitingJob>> {
    if value["status"]
        .as_str()
        .is_some_and(|status| status != "waiting")
    {
        return Ok(None);
    }
    let labels = value["runs_on"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|label| label.as_str().map(str::to_owned))
        .collect();
    Ok(Some(WaitingJob {
        handle: field(value, "handle")?,
        id: JobId::new(value["id"].as_u64().context("job has no ID")?),
        run: RunId::new(value["run_id"].as_u64().context("job has no run")?),
        name: field(value, "name")?,
        labels,
    }))
}

fn job_run(repo: &ForgeRepo, value: &Value) -> Result<JobRun> {
    let number = value["index_in_repo"]
        .as_u64()
        .context("run has no number")?;
    let payload: Value = value["event_payload"]
        .as_str()
        .and_then(|payload| serde_json::from_str(payload).ok())
        .unwrap_or_default();
    let pushed = payload["ref"]
        .as_str()
        .filter(|reference| reference.starts_with("refs/"));
    let (trigger, reference) = match (super::runs::on_pull_head(value), pushed) {
        (true, _) => {
            let number = super::runs::pull_of(value).context("the PR run names no PR")?;
            let reference = format!("refs/pull/{number}/head");
            (Trigger::Pull { number }, Some(reference))
        }
        (_, Some(reference)) => {
            let trigger = match reference.strip_prefix("refs/heads/") {
                Some(branch) => Trigger::Branch(branch.to_owned()),
                None => Trigger::Other,
            };
            (trigger, Some(reference.to_owned()))
        }
        (_, None) => (Trigger::Other, None),
    };
    Ok(JobRun {
        url: ItemRef::numbered(repo, LinkKind::Ci, number)?,
        workflow: value["workflow_id"].as_str().map(str::to_owned),
        commit: super::runs::commit_of(value)
            .context("run has no commit")?
            .into(),
        trigger,
        reference,
        fork: super::runs::on_fork(value),
    })
}

fn register(repo: &ForgeRepo, name: &str) -> Request {
    registration(repo.repo_endpoint("actions/runners"), name)
}

fn registered(value: &Value) -> Result<RegisteredRunner> {
    Ok(RegisteredRunner {
        id: value["id"]
            .as_u64()
            .map(RunnerId::new)
            .context("registered runner has no ID")?,
        uuid: field(value, "uuid")?,
        token: field(value, "token")?,
    })
}

fn job_command(repo: &ForgeRepo, launch: &JobLaunch<'_>) -> Result<JobCommand> {
    let runner = launch
        .runner
        .context("Forgejo runs a job only on the repository's runner")?;
    let token_file = launch.work_dir.join("token");
    let config_file = launch.work_dir.join("config.yaml");
    let mut argv: Vec<OsString> = vec![
        launch.program.into(),
        "--config".into(),
        config_file.clone().into(),
        "one-job".into(),
        "--url".into(),
        repo.instance_url().into(),
        "--uuid".into(),
        runner.uuid.clone().into(),
        "--token-url".into(),
        file_url(&token_file)?,
        "--handle".into(),
        launch.job.handle.clone().into(),
    ];
    for label in backend_labels(launch.labels, &launch.backend) {
        argv.extend(["--label".into(), label.into()]);
    }
    let config = runner_config(launch.work_dir, &launch.backend, launch.cache)?;
    Ok(JobCommand {
        argv: backend_argv(argv, &launch.backend),
        files: vec![(token_file, runner.token.clone()), (config_file, config)],
        ..JobCommand::default()
    })
}

/// Each of `labels` on `backend`, as `forgejo-runner` takes a label: the
/// runner picks a job's backend by the labels it runs on, so every label
/// names the one Shoal chose.
fn backend_labels(labels: &[String], backend: &JobBackend<'_>) -> Vec<String> {
    let scheme = match backend {
        JobBackend::Host { .. } => "host".to_owned(),
        JobBackend::Container(containers) => format!("docker://{}", containers.image),
    };
    (labels.iter())
        .map(|label| format!("{label}:{scheme}"))
        .collect()
}

/// `argv` on `backend`. A container job's runner gets the API of the
/// runtime Shoal recorded for it through `env`, which sets `DOCKER_HOST`
/// last: the worker applies the workspace's configured variables after a
/// command's own, and one of them must not move the job to another API.
fn backend_argv(argv: Vec<OsString>, backend: &JobBackend<'_>) -> Vec<OsString> {
    match backend {
        JobBackend::Host { .. } => argv,
        JobBackend::Container(containers) => {
            let docker_host = format!("DOCKER_HOST={}", containers.docker_host);
            let prefix = [ENV_PROGRAM.into(), docker_host.into()];
            prefix.into_iter().chain(argv).collect()
        }
    }
}

/// The `env` every Unix Shoal runs on keeps at this path.
const ENV_PROGRAM: &str = "/usr/bin/env";

/// The runner's configuration: its files in `work`, and what `backend`
/// gives the job. Its steps and `env` context get the backend's variables
/// through `runner.envs`. A container job's containers carry its labels,
/// mount only its directories of the host and reach no runtime. The job's
/// cache requests go to `cache`, else the job has no cache: the runner's
/// own server would share one directory with every other job's.
fn runner_config(
    work: &Path,
    backend: &JobBackend<'_>,
    cache: Option<&JobCache>,
) -> Result<String> {
    let work = work
        .to_str()
        .context("the job's work directory is not UTF-8")?;
    let env = match backend {
        JobBackend::Host { env } => env,
        JobBackend::Container(containers) => containers.env.as_slice(),
    };
    let envs: String = (env.iter())
        .map(|(name, value)| format!("    {}: {}\n", yaml_scalar(name), yaml_scalar(value)))
        .collect();
    let mut config = format!(
        "log:\n  level: info\nrunner:\n  file: {}\n  capacity: 1\n  envs:\n{envs}host:\n  workdir_parent: {}\n",
        yaml_scalar(&format!("{work}/.runner")),
        yaml_scalar(&format!("{work}/host")),
    );
    config.push_str(&cache_section(backend, cache));
    if let JobBackend::Container(containers) = backend {
        config.push_str(&container_section(containers, cache.is_some())?);
    }
    Ok(config)
}

/// The name a job's containers reach the host by, which
/// [`container_section`] maps to the host's address on their network.
const CONTAINER_HOST: &str = "host.docker.internal";

/// The `cache` section that sends the job's requests through the runner's
/// proxy to `cache`. The job reaches the proxy on the host: on the loopback
/// interface from the host, by [`CONTAINER_HOST`] from a container.
fn cache_section(backend: &JobBackend<'_>, cache: Option<&JobCache>) -> String {
    let Some(cache) = cache else {
        return "cache:\n  enabled: false\n".to_owned();
    };
    let host = match backend {
        JobBackend::Host { .. } => "127.0.0.1",
        JobBackend::Container(_) => CONTAINER_HOST,
    };
    format!(
        "cache:\n  enabled: true\n  external_server: {}\n  secret: {}\n  host: {}\n",
        yaml_scalar(&cache.server),
        yaml_scalar(&cache.secret),
        yaml_scalar(host),
    )
}

/// The `container` section for `containers`: a network of the job's own,
/// its labels on every container, its mounts of the host and no other, and
/// `-` for the host, which mounts the runtime's socket in no container.
/// With a `cache`, [`CONTAINER_HOST`] names the host's address on the
/// job's network, as the runtime's `host-gateway` gives it.
fn container_section(containers: &JobContainers, cache: bool) -> Result<String> {
    let host = (cache.then(|| format!("--add-host={CONTAINER_HOST}:host-gateway"))).map(Ok);
    let labels = (containers.labels.iter()).map(|(name, value)| {
        let label = format!("{name}={value}");
        Ok(format!("--label {}", shlex::try_quote(&label)?))
    });
    let mounts = (containers.mounts.iter()).map(|mount| {
        let (source, target) = (mount_path(&mount.source)?, mount_path(&mount.target)?);
        Ok(format!(
            "--volume {}",
            shlex::try_quote(&format!("{source}:{target}"))?
        ))
    });
    let options: Vec<String> = host
        .into_iter()
        .chain(labels)
        .chain(mounts)
        .collect::<Result<_>>()?;
    // forgejo-runner drops a mount whose source no entry here matches, as a
    // glob.
    let valid: Vec<String> = (containers.mounts.iter())
        .map(|mount| {
            Ok(format!(
                "\n    - {}",
                yaml_scalar(&glob_literal(mount_path(&mount.source)?))
            ))
        })
        .collect::<Result<_>>()?;
    let valid = if valid.is_empty() {
        " []".to_owned()
    } else {
        valid.concat()
    };
    Ok(format!(
        "container:\n  network: \"\"\n  privileged: false\n  options: {}\n  valid_volumes:{valid}\n  docker_host: \"-\"\n",
        yaml_scalar(&options.join(" ")),
    ))
}

/// `path` as a `--volume` takes it, which separates its fields by colons.
fn mount_path(path: &Path) -> Result<&str> {
    let text = (path.to_str()).with_context(|| format!("{} is not UTF-8", path.display()))?;
    ensure!(
        !text.contains(':'),
        "a job's container cannot mount {text}, whose path holds a colon"
    );
    Ok(text)
}

/// `text` as a glob that matches it alone.
fn glob_literal(text: &str) -> String {
    let mut glob = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '\\') {
            glob.push('\\');
        }
        glob.push(c);
    }
    glob
}

/// `text` as a YAML scalar: JSON strings are YAML scalars, quoted however
/// the text is spelt.
fn yaml_scalar(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}

fn field(value: &Value, name: &str) -> Result<String> {
    value[name]
        .as_str()
        .map(str::to_owned)
        .with_context(|| format!("the forge's answer has no {name}"))
}

#[cfg(test)]
mod tests;
