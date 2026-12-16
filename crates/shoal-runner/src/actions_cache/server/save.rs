use std::io::SeekFrom;

use anyhow::Context as _;
use http_body_util::BodyExt as _;
use hyper::{Request, Response, StatusCode, body::Incoming, header::CONTENT_RANGE};
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _};

use super::{
    super::{
        Job,
        routes::chunk_start,
        selection::{Entry, EntryId},
    },
    Body, Refusal, blocking, json_response, refuse,
};
use crate::time::UnixTime;

#[derive(Deserialize)]
struct Reservation {
    key: String,
    version: String,
}

/// Reserve an entry in the scope `job` saves to, for the key and version
/// the request's body names.
pub(super) async fn reserve(job: &Job, body: Incoming) -> Result<Response<Body>, Refusal> {
    let Some(scope) = job.scopes.save.clone() else {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "a run on no ref saves no entry",
        ));
    };
    let body = body.collect().await?.to_bytes();
    let reservation: Reservation = serde_json::from_slice(&body)
        .map_err(|error| Refusal(StatusCode::BAD_REQUEST, error.into()))?;
    let now = UnixTime::now();
    let entry = Entry {
        key: reservation.key.to_lowercase(),
        version: reservation.version,
        scope,
        created_at: now,
        used_at: now,
        complete: false,
    };
    let entries = job.entries.clone();
    let id = blocking(move || entries.reserve(&entry)).await?;
    Ok(json_response(StatusCode::OK, &json!({"cacheId": id.get()})))
}

/// Write a chunk of entry `id`'s archive at the offset its Content-Range
/// names.
pub(super) async fn upload(
    job: &Job,
    id: EntryId,
    request: Request<Incoming>,
) -> Result<Response<Body>, Refusal> {
    uploading(job, id).await?;
    let start = (request.headers().get(CONTENT_RANGE))
        .and_then(|range| range.to_str().ok())
        .and_then(chunk_start)
        .ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "the chunk has no Content-Range"))?;
    let path = job.entries.upload(id);
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .await
        .with_context(|| format!("open {}", path.display()))?;
    file.seek(SeekFrom::Start(start)).await?;
    let mut body = request.into_body();
    while let Some(frame) = body.frame().await {
        if let Ok(data) = frame?.into_data() {
            file.write_all(&data).await?;
        }
    }
    file.flush().await?;
    Ok(json_response(StatusCode::OK, &json!({})))
}

/// Complete entry `id`, which restores can then find.
pub(super) async fn commit(job: &Job, id: EntryId) -> Result<Response<Body>, Refusal> {
    let entry = uploading(job, id).await?;
    let entries = job.entries.clone();
    blocking(move || entries.commit(id, entry)).await?;
    Ok(json_response(StatusCode::OK, &json!({})))
}

/// The entry `id` that `job` saves, which is still uploading.
async fn uploading(job: &Job, id: EntryId) -> Result<Entry, Refusal> {
    let entries = job.entries.clone();
    let entry = (blocking(move || entries.read(id)).await?)
        .ok_or_else(|| refuse(StatusCode::NOT_FOUND, "no such entry"))?;
    if job.scopes.save.as_ref() != Some(&entry.scope) {
        return Err(refuse(StatusCode::FORBIDDEN, "the entry is another ref's"));
    }
    if entry.complete {
        return Err(refuse(StatusCode::BAD_REQUEST, "the entry is complete"));
    }
    Ok(entry)
}
