//! Fetching a file from a forge's web host, following redirects to the
//! storage that serves it, which never receives the login.
use anyhow::Result;

use crate::transport::{account::Account, api::Request, http, response::Fetched};
use shoal_forge_types::ForgeRepo;

/// The largest file Shoal downloads, which is also the largest it attaches.
pub(crate) const MAX_DOWNLOAD_BYTES: usize = 100 * 1024 * 1024;

/// The file at `url`, a GET signed in as `account` to `repo`'s host.
pub(crate) async fn fetch(repo: &ForgeRepo, account: &Account, url: &str) -> Result<Fetched> {
    let signature = account.authorization(repo).await?;
    let request = Request::download(url.to_owned());
    http::fetch(account.http(), url, signature, &request).await
}
