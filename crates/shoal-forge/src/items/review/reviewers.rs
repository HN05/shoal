use anyhow::Result;

use crate::{
    items::{item::ItemRequests, review::Reviews},
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{link::ItemKind, review::reviewers::Reviewer},
    numbers::PullNumber,
};

pub(crate) fn team_name(name: &str) -> Option<(&str, &str)> {
    name.split_once('/')
}

#[shoal_forge_derive::extension(pub ReviewerRequests)]
impl ForgeRepo {
    pub async fn reviewers(&self, account: &Account, number: PullNumber) -> Result<Vec<Reviewer>> {
        // Boxed so each forge's user and team reads stay off the caller's stack.
        let kind = self.kind();
        let (pr, candidates) = tokio::try_join!(
            self.read(account, ItemKind::Pr, number.get()),
            Box::pin(kind.reviewers(self, account)),
        )?;
        Ok(candidates
            .into_iter()
            .filter(|reviewer| reviewer.team || pr.author.as_ref() != Some(&reviewer.name))
            .collect())
    }
}

#[cfg(test)]
mod tests;
