//! The images that jobs in their workspace's containers run in. A job's
//! workspace starts from the seed built in `[setup.seed] image` before Shoal
//! can see the job's own image, since the forge's listing of waiting jobs
//! does not name it. Shoal reads the image once the job starts, and tells
//! the user when its name differs, once per pair of names.
use std::collections::HashSet;

use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{alerts::AlertKind, model::in_workspace_containers};

use super::{ClaimedJob, claimed, containers::records, lock};
use crate::{Runner, daemon::Daemon, log};

/// What the runner keeps of the images of jobs in their workspace's
/// containers.
#[derive(Default)]
pub(crate) struct JobImages {
    /// The workspaces of the running jobs whose image was read.
    read: std::sync::Mutex<HashSet<SpaceId>>,
    /// The pairs of a repository's seed image and a job's image whose
    /// difference the user heard of.
    told: std::sync::Mutex<HashSet<(RepositoryId, Option<String>, String)>>,
}

impl Runner {
    /// Read the image of each running job in its workspace's containers
    /// once its container exists, and tell the user of one whose name
    /// differs from the one its repository's seed builds in.
    pub(super) async fn check_job_images(&self, daemon: &dyn Daemon) {
        let state = self.store.state();
        let claims = claimed::claims(&state);
        let recorded = records::all(&state);
        drop(state);
        let images = &self.jobs.images;
        let running: HashSet<SpaceId> = claims.iter().map(|job| job.space_id.clone()).collect();
        lock(&images.read).retain(|space| running.contains(space));
        for job in claims
            .iter()
            .filter(|job| in_workspace_containers(&job.job.job.labels))
        {
            if lock(&images.read).contains(&job.space_id) {
                continue;
            }
            let Some(recorded) = recorded
                .iter()
                .find(|recorded| recorded.space == job.space_id)
            else {
                continue;
            };
            let containers = daemon.job_containers();
            match containers
                .job_image(&recorded.docker_host, &job.space_id)
                .await
            {
                Ok(Some(image)) => {
                    lock(&images.read).insert(job.space_id.clone());
                    self.compare_job_image(daemon, job, image).await;
                }
                Ok(None) => {}
                Err(error) => log!("runner: the image of {}: {error:#}", job.job.job.name),
            }
        }
    }

    /// Tell the user when `job` runs in `image`, whose name differs from
    /// the one its repository's seed builds in, unless they heard of that
    /// pair of names or the repository builds no seed.
    async fn compare_job_image(&self, daemon: &dyn Daemon, job: &ClaimedJob, image: String) {
        let config = self.config();
        let settings = daemon
            .settings()
            .repository_settings_from(&config, &job.repository_id)
            .await;
        let seed = match settings {
            Ok(settings) if !settings.setup.builds_seed() => return,
            Ok(settings) => settings.setup.seed.image.clone(),
            Err(error) => {
                return log!("runner: the seed image of {}: {error:#}", job.job.job.name);
            }
        };
        if !differs(seed.as_deref(), &image) {
            return;
        }
        let pair = (job.repository_id.clone(), seed.clone(), image.clone());
        if !lock(&self.jobs.images.told).insert(pair) {
            return;
        }
        let message = mismatch_message(&job.job.job.name, seed.as_deref(), &image);
        let alert = NewAlert::shoal(AlertKind::SeedImageDiffers, About::named(None), message);
        self.notifications.notify_user(alert).await;
    }
}

/// Whether a job in `image` starts without a seed built in `seed`, the
/// image `[setup.seed] image` names, by their names in full.
fn differs(seed: Option<&str>, image: &str) -> bool {
    seed.is_none_or(|seed| canonical_image(seed) != canonical_image(image))
}

/// What tells the user that the job `name` runs in `image` while the seed
/// builds in `seed`: its workspace may have started from outputs built in
/// `seed`, or without the seed where none builds in an image.
fn mismatch_message(name: &str, seed: Option<&str>, image: &str) -> String {
    let consequence = match seed {
        Some(seed) => format!(
            "`[setup.seed] image` names {seed}, so its workspace may have started from \
             outputs built in {seed}, which may not fit {image}"
        ),
        None => "`[setup.seed] image` names none, so it started without the seed".to_owned(),
    };
    format!(
        "CI job {name} runs in {image}, and {consequence}. Set `[setup.seed] image` to the \
         image the repository's `[shoal, docker]` jobs run in."
    )
}

/// `name` as its registry names it in full: Docker Hub's images under
/// `docker.io` and their official ones under `library`, and the tag
/// `latest` where it names no tag or digest. Docker and Podman list one
/// image under either form.
fn canonical_image(name: &str) -> String {
    let (named, digest) = match name.split_once('@') {
        Some((named, digest)) => (named, Some(digest)),
        None => (name, None),
    };
    let last = named.rfind('/').map_or(0, |slash| slash + 1);
    let (repository, tag) = match named[last..].rfind(':') {
        Some(colon) => (&named[..last + colon], Some(&named[last + colon + 1..])),
        None => (named, None),
    };
    let (registry, path) = match repository.split_once('/') {
        Some((first, path)) if first.contains(['.', ':']) || first == "localhost" => {
            (first, path.to_owned())
        }
        _ => ("docker.io", repository.to_owned()),
    };
    let path = match registry == "docker.io" && !path.contains('/') {
        true => format!("library/{path}"),
        false => path,
    };
    let reference = match (tag, digest) {
        (None, None) => ":latest".to_owned(),
        (tag, digest) => {
            let tag = tag.map(|tag| format!(":{tag}")).unwrap_or_default();
            let digest = digest
                .map(|digest| format!("@{digest}"))
                .unwrap_or_default();
            format!("{tag}{digest}")
        }
    };
    format!("{registry}/{path}{reference}")
}

#[cfg(test)]
mod tests;
