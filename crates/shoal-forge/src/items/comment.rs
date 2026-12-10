use anyhow::{Result, bail, ensure};

use crate::{
    items::{
        ItemShapes, Items,
        action::Acted,
        attach::{AttachSteps, Holder},
        discussion::Views,
        item::ItemRequests,
        reaction::Subject,
    },
    transport::{account::Account, api::TransportRequests},
    updates::{COMMENT_KEY, Edited, posted_key},
};
use shoal_forge_types::{
    ForgeRepo,
    activity::view::Details,
    items::{comment::CommentEdit, link::ItemKind},
    numbers::CommentId,
};

pub(crate) struct Shown<'a> {
    pub subject: Subject,
    pub author: &'a str,
    pub body: &'a str,
}

pub(crate) struct Found {
    pub subject: Subject,
    pub author: String,
    pub body: String,
}

#[shoal_forge_derive::extension(pub(crate) CommentRequests)]
impl ForgeRepo {
    /// Forges number comments and inline comments apart, or let a comment
    /// endpoint reach another item's, so the comment is found among the item's.
    pub(crate) async fn find_comment(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        comment: CommentId,
    ) -> Result<Found> {
        let mut details = self
            .kind()
            .view_details(self, account, kind, number, true)
            .await?;
        let mut errors = Vec::new();
        details.reviews = self
            .kind()
            .view_discussion(self, account, kind, number, &mut details, &mut errors)
            .await?;
        let found = comments(&details).find(|shown| {
            matches!(shown.subject, Subject::Comment(id) | Subject::ReviewComment(id) if id == comment)
        });
        let item = kind.selector(number);
        match (found, errors.as_slice()) {
            (Some(shown), _) => Ok(Found {
                subject: shown.subject,
                author: shown.author.to_owned(),
                body: shown.body.to_owned(),
            }),
            (None, []) => bail!("{item} has no comment {comment}"),
            (None, errors) => bail!(
                "{item} has no comment {comment} that Shoal could read: {}",
                errors.join("; ")
            ),
        }
    }

    /// A comment that already says the new body is left unchanged, so its key
    /// does not wait for a change that never comes.
    pub(crate) async fn edit_own_comment(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        edit: &CommentEdit,
        per_item: bool,
    ) -> Result<Acted> {
        let item = self.read(account, kind, number).await?.item;
        let found = self
            .find_comment(account, kind, number, edit.comment)
            .await?;
        self.ensure_own(account, kind, number, &found, edit.comment)
            .await?;
        let body = self.edited_body(account, &found, edit, per_item).await?;
        let authored = if found.body == body {
            Vec::new()
        } else {
            self.replace_body(account, kind, number, &found, &body)
                .await?
        };
        Ok(Acted {
            item,
            authored,
            edited: Edited::default(),
        })
    }

    async fn edited_body(
        &self,
        account: &Account,
        found: &Found,
        edit: &CommentEdit,
        per_item: bool,
    ) -> Result<String> {
        let body = edit.body.as_deref().unwrap_or(&found.body);
        if edit.attachments.is_empty() {
            return Ok(body.to_owned());
        }
        let holder = if per_item {
            Holder::Comment(edit.comment)
        } else {
            Holder::Repository
        };
        self.attach(account, holder, body, &edit.attachments).await
    }

    /// An account with the forge's admin rights could otherwise change
    /// another's comment.
    async fn ensure_own(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        found: &Found,
        comment: CommentId,
    ) -> Result<()> {
        ensure!(
            self.kind()
                .wrote(self, account, kind, number, found)
                .await?,
            "comment {comment} was written by {}, not by the login Shoal acts as",
            found.author
        );
        Ok(())
    }

    async fn replace_body(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        found: &Found,
        body: &str,
    ) -> Result<Vec<String>> {
        let request = self
            .kind()
            .edit_comment(self, kind, number, found.subject, body)?
            .repeatable();
        let response = self.send(account, &request).await?;
        let key = match found.subject {
            Subject::ReviewComment(_) => self.kind().reply_key(),
            _ => COMMENT_KEY,
        };
        Ok(posted_key(key, &response).into_iter().collect())
    }
}

pub(crate) fn comments(details: &Details) -> impl Iterator<Item = Shown<'_>> {
    let comments = details.comments.iter().flatten().map(|comment| Shown {
        subject: Subject::Comment(comment.id),
        author: &comment.author,
        body: &comment.body,
    });
    let review_comments = details
        .reviews
        .iter()
        .flatten()
        .flat_map(|review| &review.comments)
        .map(|comment| Shown {
            subject: Subject::ReviewComment(comment.id),
            author: &comment.author,
            body: &comment.body,
        });
    comments.chain(review_comments)
}

#[cfg(test)]
mod tests;
