use std::path::Path;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::{
    capability::CapabilityRequests,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
        download,
        response::Fetched,
    },
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::{Capability, Supports},
    items::attach::{Attachment, Media, check_all, references::replace_images},
    numbers::CommentId,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Attachments: Supports {
    async fn repository_id(&self, _repo: &ForgeRepo, _account: &Account) -> Result<Option<u64>> {
        Ok(None)
    }

    async fn check_uploads(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _attachments: &[Attachment],
    ) -> Result<bool> {
        Ok(false)
    }

    /// The host's token goes only to the host the URL names, so storage the
    /// file redirects to gets none.
    async fn download(&self, repo: &ForgeRepo, account: &Account, url: &str) -> Result<Fetched> {
        download::fetch(repo, account, url).await
    }

    fn upload(
        &self,
        repo: &ForgeRepo,
        holder: Holder,
        attachment: &Attachment,
        repository: Option<u64>,
    ) -> Result<Request>;

    fn uploaded_url(&self, response: &Value) -> Result<String> {
        served_at(response, "url")
    }

    fn markup(&self, attachment: &Attachment, alt: &str, url: &str) -> String {
        match attachment.media() {
            Media::File => link(alt, url),
            Media::Image | Media::Video => image(alt, url),
        }
    }
}

pub(crate) fn served_at(response: &Value, field: &str) -> Result<String> {
    response[field]
        .as_str()
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
        .context("the forge did not report where it saved the file")
}

pub(crate) fn image(alt: &str, url: &str) -> String {
    format!("!{}", link(alt, url))
}

pub(crate) fn link(text: &str, url: &str) -> String {
    format!("[{}]({url})", text.replace(['[', ']'], ""))
}

pub(crate) fn embed(
    body: &str,
    attachments: &[Attachment],
    embed: impl Fn(usize, &str) -> String,
) -> String {
    let mut referenced = vec![false; attachments.len()];
    let mut body = replace_images(body, |image| {
        let index = attachments
            .iter()
            .position(|attachment| Path::new(image.target) == attachment.path)?;
        referenced[index] = true;
        let alt = Some(image.alt)
            .filter(|alt| !alt.trim().is_empty())
            .or(attachments[index].alt.as_deref())
            .unwrap_or(attachments[index].name());
        Some(embed(index, alt))
    });
    for (index, attachment) in attachments.iter().enumerate() {
        if referenced[index] {
            continue;
        }
        let alt = attachment.alt.as_deref().unwrap_or(attachment.name());
        if !body.trim().is_empty() {
            body = format!("{}\n\n", body.trim_end());
        }
        body.push_str(&embed(index, alt));
    }
    body
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    Repository,
    Item(u64),
    Comment(CommentId),
}

pub(crate) struct Pending {
    pub body: String,
    pub attachments: Vec<Attachment>,
}

#[shoal_forge_derive::extension(pub AttachRequests, pub(crate) AttachSteps)]
impl ForgeRepo {
    pub async fn check_uploads(
        &self,
        account: &Account,
        attachments: &[Attachment],
    ) -> Result<bool> {
        if attachments.is_empty() {
            return Ok(false);
        }
        self.require(Capability::Attachments)?;
        check_all(attachments)?;
        self.kind().check_uploads(self, account, attachments).await
    }

    pub(crate) async fn new_body(
        &self,
        account: &Account,
        body: &str,
        attachments: &[Attachment],
        per_item: bool,
    ) -> Result<(String, Option<Pending>)> {
        if attachments.is_empty() {
            return Ok((body.to_owned(), None));
        }
        if !per_item {
            let body = self
                .attach(account, Holder::Repository, body, attachments)
                .await?;
            return Ok((body, None));
        }
        let named = embed(body, attachments, |index, _| {
            format!("`{}`", attachments[index].name())
        });
        let pending = Pending {
            body: body.to_owned(),
            attachments: attachments.to_vec(),
        };
        Ok((named, Some(pending)))
    }

    pub(crate) async fn attach(
        &self,
        account: &Account,
        holder: Holder,
        body: &str,
        attachments: &[Attachment],
    ) -> Result<String> {
        let repository = self.kind().repository_id(self, account).await?;
        let mut urls = Vec::new();
        for attachment in attachments {
            let request = self.kind().upload(self, holder, attachment, repository)?;
            let response = self
                .send(account, &request)
                .await
                .with_context(|| format!("could not upload {}", attachment.path.display()))?;
            urls.push(self.kind().uploaded_url(&response)?);
        }
        Ok(embed(body, attachments, |index, alt| {
            self.kind().markup(&attachments[index], alt, &urls[index])
        }))
    }
}

#[cfg(test)]
mod tests;
