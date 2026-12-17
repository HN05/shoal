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
    activity::{posts::Post, view::Details},
    items::{comment::CommentEdit, link::ItemKind},
};

pub(crate) struct Found {
    pub subject: Subject,
    pub author: String,
    pub body: String,
}

#[shoal_forge_derive::extension(pub(crate) CommentRequests)]
impl ForgeRepo {
    /// The post `post` of the item: its body, post 1, or a comment in the
    /// order [`Details::number_posts`] numbers them, which needs every
    /// comment of the item.
    pub(crate) async fn find_post(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        post: u32,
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
        let selector = format!("{}/post{post}", kind.selector(number));
        ensure!(
            errors.is_empty(),
            "Shoal could not read every comment of {}, so it cannot tell which is {selector}: {}",
            kind.selector(number),
            errors.join("; ")
        );
        details.number_posts();
        let found = match details.post(post) {
            Some(Post::Body) => Found {
                subject: Subject::Item,
                author: details.author.clone(),
                body: details.body.clone(),
            },
            Some(Post::Comment(comment)) => Found {
                subject: Subject::Comment(comment.id),
                author: comment.author.clone(),
                body: comment.body.clone(),
            },
            Some(Post::ReviewComment(comment)) => Found {
                subject: Subject::ReviewComment(comment.id),
                author: comment.author.clone(),
                body: comment.body.clone(),
            },
            None => bail!("{selector} does not exist"),
        };
        Ok(found)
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
        let found = self.find_post(account, kind, number, edit.post).await?;
        let selector = format!("{}/post{}", kind.selector(number), edit.post);
        let Some(comment) = found.subject.comment() else {
            let item = kind.selector(number);
            bail!("{selector} is the body of {item}, which shoal {kind} edit --body changes");
        };
        self.ensure_own(account, kind, number, &found, &selector)
            .await?;
        let holder = match per_item {
            true => Holder::Comment(comment),
            false => Holder::Repository,
        };
        let body = self.edited_body(account, &found, edit, holder).await?;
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
        holder: Holder,
    ) -> Result<String> {
        let body = edit.body.as_deref().unwrap_or(&found.body);
        if edit.attachments.is_empty() {
            return Ok(body.to_owned());
        }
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
        selector: &str,
    ) -> Result<()> {
        ensure!(
            self.kind()
                .wrote(self, account, kind, number, found)
                .await?,
            "{selector} was written by {}, not by the login Shoal acts as",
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

/// The comments of `details`, discussion comments before inline ones.
pub(crate) fn comment_subjects(details: &Details) -> impl Iterator<Item = Subject> + '_ {
    let comments = (details.comments.iter().flatten()).map(|comment| Subject::Comment(comment.id));
    let review_comments = (details.reviews.iter().flatten())
        .flat_map(|review| &review.comments)
        .map(|comment| Subject::ReviewComment(comment.id));
    comments.chain(review_comments)
}

#[cfg(test)]
mod tests;
