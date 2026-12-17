use std::path::Path;

use http_body_util::Full;
use hyper::{Request, body::Bytes, header::CONTENT_RANGE};
use serde_json::Value;

use super::{
    super::{Job, entries::Entries, scopes::Scopes, selection::EntryId, signed::Signer},
    *,
};

const MAIN: &str = "refs/heads/main";
const PR: &str = "refs/pull/3/head";

/// A job that saves under `save` and restores from `restore`, over the
/// entries in `dir`.
fn job(dir: &Path, save: Option<&str>, restore: &[&str]) -> Job {
    Job {
        entries: Entries::new(dir.to_owned()),
        scopes: Scopes {
            restore: restore.iter().map(|scope| (*scope).to_owned()).collect(),
            save: save.map(str::to_owned),
        },
    }
}

fn main_job(dir: &Path) -> Job {
    job(dir, Some(MAIN), &[MAIN])
}

fn pr_job(dir: &Path) -> Job {
    job(dir, Some(PR), &[PR, MAIN])
}

fn status(answer: Result<Response<Body>, Refusal>) -> StatusCode {
    match answer {
        Ok(response) => response.status(),
        Err(Refusal(status, _)) => status,
    }
}

async fn bytes(response: Response<Body>) -> Bytes {
    response.into_body().collect().await.unwrap().to_bytes()
}

async fn json(response: Response<Body>) -> Value {
    serde_json::from_slice(&bytes(response).await).unwrap()
}

async fn reserve(job: &Job, key: &str) -> EntryId {
    let body = Full::new(Bytes::from(
        json!({"key": key, "version": "v1"}).to_string(),
    ));
    let Ok(response) = save::reserve(job, body).await else {
        panic!("the reservation of {key} was refused");
    };
    let id = json(response).await["cacheId"].as_u64().unwrap();
    EntryId::parse(&id.to_string()).unwrap()
}

async fn upload(job: &Job, id: EntryId, archive: &'static [u8]) -> StatusCode {
    let request = Request::builder()
        .header(CONTENT_RANGE, format!("bytes 0-{}/*", archive.len()))
        .body(Full::new(Bytes::from_static(archive)))
        .unwrap();
    status(save::upload(job, id, request).await)
}

/// The archive `job` downloads for `key`, found through the proxy's
/// address the lookup gives.
async fn restored(job: &Job, key: &str) -> Option<Bytes> {
    let signer = Signer {
        repository: "team/repo".into(),
        run: "41".into(),
        proxy: "http://proxy/".into(),
        proxy_run: "p".into(),
    };
    let Ok(found) = restore::find(job, &signer, &[key.to_owned()], "v1").await else {
        panic!("the lookup of {key} was refused");
    };
    if found.status() == StatusCode::NO_CONTENT {
        return None;
    }
    let location = json(found).await["archiveLocation"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = location
        .strip_prefix("http://proxy/p/_apis/artifactcache/artifacts/")
        .and_then(EntryId::parse)
        .unwrap();
    let Ok(download) = restore::download(job, id).await else {
        panic!("the download of {location} was refused");
    };
    Some(bytes(download).await)
}

#[tokio::test]
async fn a_pr_job_restores_what_a_default_branch_job_saved() {
    let dir = tempfile::tempdir().unwrap();
    let main = main_job(dir.path());
    let id = reserve(&main, "Deps-1").await;
    assert_eq!(upload(&main, id, b"archive").await, StatusCode::OK);
    assert_eq!(status(save::commit(&main, id).await), StatusCode::OK);
    let restored = restored(&pr_job(dir.path()), "deps-1").await;
    assert_eq!(restored.as_deref(), Some(&b"archive"[..]));
}

#[tokio::test]
async fn a_default_branch_job_never_restores_or_writes_a_pr_s_entry() {
    let dir = tempfile::tempdir().unwrap();
    let (main, pr) = (main_job(dir.path()), pr_job(dir.path()));
    let id = reserve(&pr, "deps").await;
    assert_eq!(upload(&main, id, b"forged").await, StatusCode::FORBIDDEN);
    assert_eq!(status(save::commit(&main, id).await), StatusCode::FORBIDDEN);
    assert_eq!(upload(&pr, id, b"archive").await, StatusCode::OK);
    assert_eq!(status(save::commit(&pr, id).await), StatusCode::OK);
    assert_eq!(restored(&main, "deps").await, None);
    let download = restore::download(&main, id).await;
    assert_eq!(status(download), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn unknown_uploading_and_committed_entries_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let main = main_job(dir.path());
    let unknown = EntryId::from_bits(7);
    assert_eq!(
        status(save::commit(&main, unknown).await),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        status(restore::download(&main, unknown).await),
        StatusCode::NOT_FOUND
    );
    let id = reserve(&main, "deps").await;
    assert_eq!(
        status(restore::download(&main, id).await),
        StatusCode::NOT_FOUND
    );
    assert_eq!(status(save::commit(&main, id).await), StatusCode::OK);
    assert_eq!(upload(&main, id, b"late").await, StatusCode::CONFLICT);
    assert_eq!(status(save::commit(&main, id).await), StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_run_on_no_ref_reserves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let body = Full::new(Bytes::from(
        json!({"key": "deps", "version": "v1"}).to_string(),
    ));
    let answer = save::reserve(&job(dir.path(), None, &[MAIN]), body).await;
    assert_eq!(status(answer), StatusCode::FORBIDDEN);
}
