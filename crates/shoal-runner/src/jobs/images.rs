//! A job's workspace starts from the caches warmed in `[setup] image` before
//! Shoal can see the job's own image, since the forge's listing of waiting jobs
//! does not name it.
use std::collections::HashSet;

use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{alerts::AlertKind, model::in_workspace_containers};

use super::{ClaimedJob, claimed, containers::records, lock};
use crate::{Runner, daemon::Daemon, log};

#[derive(Default)]
pub(crate) struct JobImages {
    read: std::sync::Mutex<HashSet<SpaceId>>,
    told: std::sync::Mutex<HashSet<(RepositoryId, Option<String>, String)>>,
}

impl Runner {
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

    /// Tells each pair of names once, and nothing where the repository warms
    /// no cache.
    async fn compare_job_image(&self, daemon: &dyn Daemon, job: &ClaimedJob, image: String) {
        let config = self.config();
        let settings = daemon
            .settings()
            .repository_settings_from(&config, &job.repository_id)
            .await;
        let seed = match settings {
            Ok(settings) if settings.warmed_caches().next().is_none() => return,
            Ok(settings) => settings.setup.image.clone(),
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

fn differs(seed: Option<&str>, image: &str) -> bool {
    seed.is_none_or(|seed| canonical_image(seed) != canonical_image(image))
}

fn mismatch_message(name: &str, seed: Option<&str>, image: &str) -> String {
    let consequence = match seed {
        Some(seed) => format!(
            "`[setup] image` names {seed}, so its workspace may have started from \
             outputs warmed in {seed}, which may not fit {image}"
        ),
        None => "`[setup] image` names none, so it started without the warmed caches".to_owned(),
    };
    format!(
        "CI job {name} runs in {image}, and {consequence}. Set `[setup] image` to the \
         image the repository's `[shoal, docker]` jobs run in."
    )
}

/// Docker Hub's images go under `docker.io` and their official ones under
/// `library`, with the tag `latest` where the name has no tag or digest. Docker
/// and Podman list one image under either form.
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
