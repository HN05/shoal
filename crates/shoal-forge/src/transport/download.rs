use anyhow::Result;

use crate::transport::{account::Account, api::Request, http, response::Fetched};
use shoal_forge_types::{ForgeRepo, items::attach::MAX_FILE_BYTES};

pub(crate) const MAX_DOWNLOAD_BYTES: usize = MAX_FILE_BYTES as usize;

pub(crate) async fn fetch(repo: &ForgeRepo, account: &Account, url: &str) -> Result<Fetched> {
    let signature = account.authorization(repo).await?;
    let request = Request::download(url.to_owned());
    http::fetch(account.http(), url, signature, &request).await
}
