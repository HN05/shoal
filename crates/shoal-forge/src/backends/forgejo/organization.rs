use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::transport::{
    account::Account,
    api::{Request, TransportRequests},
};
use shoal_forge_types::ForgeRepo;

pub(super) async fn labels(repo: &ForgeRepo, account: &Account) -> Result<Vec<Value>> {
    if !owns(repo, account).await? {
        return Ok(Vec::new());
    }
    let owner = repo.owner();
    let endpoint = format!("orgs/{owner}/labels");
    repo.pages(account, &endpoint).await.with_context(|| {
        format!("the labels of organization {owner} need the read:organization scope")
    })
}

/// Forgejo refuses the list for a repository a user owns.
pub(super) async fn teams(repo: &ForgeRepo, account: &Account) -> Result<Option<Vec<Value>>> {
    let request = Request::get(repo.repo_endpoint("teams"));
    match repo.read_refusable(account, &request, &[405]).await? {
        Ok(Value::Array(teams)) => Ok(Some(teams)),
        Ok(_) => bail!("teams are not a list"),
        Err(_) => Ok(None),
    }
}

/// Forgejo shows an organization without a login, but not to a token without
/// the read:organization scope, which can still list the repository's teams.
async fn owns(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    let request = Request::get(format!("orgs/{}", repo.owner()));
    match repo.read_refusable(account, &request, &[403, 404]).await? {
        Ok(_) => Ok(true),
        Err(404) => Ok(false),
        Err(_) => Ok(teams(repo, account).await?.is_some()),
    }
}
