use std::future::Future;

use anyhow::{Result, anyhow};

use crate::transport::account::Account;
use shoal_forge_types::{
    ForgeRepo,
    backends::{ForgeKind, Routes},
};

pub trait HostTypes: Sync {
    fn forge_type(
        &self,
        host: &str,
        scheme: &'static str,
    ) -> impl Future<Output = Result<ForgeKind>> + Send;
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Hosting: Routes {
    async fn serves(&self, host: &ForgeRepo, account: &Account) -> Result<bool>;
}

pub async fn probe(host: &str, scheme: &'static str, account: &Account) -> Result<ForgeKind> {
    let answers = futures_util::future::join_all(ForgeKind::ALL.iter().map(|&kind| async move {
        let target = ForgeRepo::host(host, scheme, kind);
        (kind, kind.serves(&target, account).await)
    }))
    .await;
    if let Some((kind, _)) = answers
        .iter()
        .find(|(_, answer)| matches!(answer, Ok(true)))
    {
        return Ok(*kind);
    }
    let reasons: Vec<String> = answers
        .iter()
        .map(|(kind, answer)| match answer {
            Ok(_) => format!("{}: not its API", kind.name()),
            Err(error) => format!("{}: {}", kind.name(), one_line(&format!("{error:#}"))),
        })
        .collect();
    Err(anyhow!("{}", reasons.join("; "))
        .context(format!("{host} answers as none of the forges Shoal knows")))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
