use anyhow::Context as _;
use futures_util::TryStreamExt as _;
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    Response, StatusCode,
    body::Frame,
    header::{CONTENT_TYPE, HeaderValue},
};
use serde_json::json;

use super::{
    super::{Job, selection::EntryId, selection::restored, signed::Signer},
    Body, Refusal, blocking, empty_response, json_response, refuse,
};
use crate::time::UnixTime;

/// Answer a lookup with the entry `job` restores for `keys`, marked used,
/// at an address the job's proxy serves.
pub(super) async fn find(
    job: &Job,
    signer: &Signer,
    keys: &[String],
    version: &str,
) -> Result<Response<Body>, Refusal> {
    let (entries, keys, version) = (job.entries.clone(), keys.to_vec(), version.to_owned());
    let restore = job.scopes.restore.clone();
    let hit = blocking(move || {
        let listed = entries.list()?;
        let Some((id, entry)) = restored(&listed, &keys, &version, &restore).cloned() else {
            return Ok(None);
        };
        entries.used(id, entry.clone(), UnixTime::now())?;
        Ok(Some((id, entry)))
    })
    .await?;
    let Some((id, entry)) = hit else {
        return Ok(empty_response(StatusCode::NO_CONTENT));
    };
    let location = format!(
        "{}/{}/_apis/artifactcache/artifacts/{}",
        signer.proxy.trim_end_matches('/'),
        signer.proxy_run,
        id.get()
    );
    let found = json!({"result": "hit", "archiveLocation": location, "cacheKey": entry.key});
    Ok(json_response(StatusCode::OK, &found))
}

/// Stream the archive of entry `id`, which must be complete and in a scope
/// `job` restores.
pub(super) async fn download(job: &Job, id: EntryId) -> Result<Response<Body>, Refusal> {
    let entries = job.entries.clone();
    let entry = (blocking(move || entries.read(id)).await?)
        .filter(|entry| entry.complete && job.scopes.restore.contains(&entry.scope))
        .ok_or_else(|| refuse(StatusCode::NOT_FOUND, "no such entry"))?;
    let path = job.entries.archive(id);
    let file = tokio::fs::File::open(&path)
        .await
        .with_context(|| format!("open {} of {}", path.display(), entry.key))?;
    let frames = tokio_util::io::ReaderStream::new(file).map_ok(Frame::data);
    let mut response = Response::new(BodyExt::boxed(StreamBody::new(frames)));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    Ok(response)
}
