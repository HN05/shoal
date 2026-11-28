use anyhow::{Context, Result};
use serde_json::json;

use super::Forgejo;
use crate::{
    items::reaction::{Listed, Reactions, Subject},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{ForgeRepo, items::reaction::allowed::AllowedReactions, raw::HttpMethod};

impl Reactions for Forgejo {
    /// Forgejo lists a comment's reactions all at once, ignoring pages.
    fn pages_reactions(&self, subject: Subject) -> bool {
        subject == Subject::Item
    }

    /// Forgejo removes the account's reaction by its content.
    fn remove_reaction(&self, endpoint: String, own: &Listed) -> Result<Request> {
        Ok(Request::new(
            HttpMethod::Delete,
            endpoint,
            Some(json!({ "content": own.content })),
        ))
    }

    /// The instance's admin chooses them, under GitHub's names.
    async fn allowed_reactions(
        &self,
        repo: &ForgeRepo,
        account: &Account,
    ) -> Result<AllowedReactions> {
        let settings = repo
            .send(account, &Request::get("settings/ui".to_owned()))
            .await
            .context("read the forge's UI settings")?;
        AllowedReactions::only(&settings["allowed_reactions"])
    }
}
