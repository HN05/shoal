//! Reactions on an issue, a PR or one of their comments.
pub mod allowed;

use anyhow::{Context, Result};
use futures_util::{StreamExt as _, TryStreamExt as _};
use serde_json::Value;

use crate::{
    items::{
        action::Acted,
        comment::{self, CommentRequests},
        item::ItemRequests,
    },
    transport::{
        account::Account,
        api::{Request, TransportRequests},
        backend::Backend,
    },
    updates::Edited,
};
use shoal_forge_types::{
    ForgeRepo,
    activity::view::Details,
    backends::ForgeKind,
    items::{
        link::ItemKind,
        reaction::{Reaction, ReactionChange, allowed::AllowedReactions},
    },
    numbers::CommentId,
};

/// How the forge's API shapes reactions: where it keeps them, how it lists
/// one, and the request that adds one.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait ReactionShapes {
    /// The endpoint that lists the reactions on `subject` of item `number`.
    fn reactions_endpoint(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        subject: Subject,
    ) -> Result<String>;

    /// A reaction as the forge lists it, with GitHub's name for its content.
    fn listed_reaction(&self, reaction: &Value) -> Result<Listed>;

    /// The request that adds a reaction of `content` to the reactions at
    /// `endpoint`.
    fn add_reaction(&self, endpoint: String, content: &str) -> Result<Request>;
}

/// How the forge lists, adds and removes reactions.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Reactions: ReactionShapes {
    /// Whether the forge lists the reactions on `subject` in pages; by
    /// default it does.
    fn pages_reactions(&self, _subject: Subject) -> bool {
        true
    }

    /// The content [`ReactionShapes::listed_reaction`] reports for a reaction the
    /// forge names `name`; by default the name itself.
    fn reaction_content(&self, name: &str) -> String {
        name.to_owned()
    }

    /// The request that removes `own`, the account's reaction, from the
    /// reactions at `endpoint`.
    fn remove_reaction(&self, endpoint: String, own: &Listed) -> Result<Request>;

    /// The reactions the forge allows; by default GitHub's, and only those.
    async fn allowed_reactions(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
    ) -> Result<AllowedReactions> {
        Ok(AllowedReactions::github(false))
    }
}

/// Reaction lists read at once for a view.
const CONCURRENT_READS: usize = 8;

/// What a reaction is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Subject {
    /// The issue or PR itself.
    Item,
    /// A discussion comment.
    Comment(CommentId),
    /// An inline comment on a PR's diff.
    ReviewComment(CommentId),
}

/// A reaction as the forge lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The forge's ID for it, where it has one.
    pub id: Value,
    pub content: String,
    pub login: String,
}

impl Listed {
    /// The reaction's numeric ID, which some forges remove it by.
    pub(crate) fn number(&self) -> Result<u64> {
        self.id
            .as_u64()
            .context("the forge did not report the reaction's ID")
    }
}

/// Reacting to items and comments.
#[shoal_forge_derive::extension(pub(crate) ReactionRequests)]
impl ForgeRepo {
    /// Fill the reactions of the item `details` describes and of its
    /// comments, as the login of `account` sees them.
    pub(crate) async fn view_reactions(
        &self,
        account: &Account,
        kind: ItemKind,
        details: &mut Details,
    ) -> Result<()> {
        let login = self.kind().own_login(self, account).await?;
        let subjects = subjects(details);
        let reactions = self
            .tallied_reactions(account, kind, details.number, &subjects, login.as_deref())
            .await?;
        place(details, reactions);
        Ok(())
    }

    /// The reactions on each of `subjects` of item `number` as `login`
    /// sees them, in the same order, read a few at a time.
    async fn tallied_reactions(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        subjects: &[Subject],
        login: Option<&str>,
    ) -> Result<Vec<Vec<Reaction>>> {
        // Owned subjects keep the reads Send for callers that spawn them.
        futures_util::stream::iter(subjects.iter().copied())
            .map(|subject| async move {
                let listed = self
                    .listed_reactions(account, kind, number, subject)
                    .await?;
                Ok::<_, anyhow::Error>(tally(&listed, login))
            })
            .buffered(CONCURRENT_READS)
            .try_collect()
            .await
    }

    /// Apply `change` to item `number` as `account`, leaving a reaction that
    /// is already as asked unchanged, and return the item, which a reaction
    /// does not change. The item and comment are checked before anything is
    /// sent.
    pub(crate) async fn react(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        change: &ReactionChange,
    ) -> Result<Acted> {
        let item = self.read(account, kind, number).await?.item;
        let subject = match change.comment {
            Some(id) => self.find_comment(account, kind, number, id).await?.subject,
            None => Subject::Item,
        };
        let request = self
            .plan_reaction(account, kind, number, subject, change)
            .await?;
        if let Some(request) = &request {
            self.send(account, request).await?;
        }
        Ok(Acted {
            item,
            authored: Vec::new(),
            edited: Edited::default(),
        })
    }

    /// The request that makes `change` to the reactions on `subject`, after
    /// reading them; none when the account's reaction is already as asked.
    async fn plan_reaction(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        subject: Subject,
        change: &ReactionChange,
    ) -> Result<Option<Request>> {
        let content = self.kind().reaction_content(&change.content);
        let login = (self.kind().own_login(self, account).await?)
            .context("reacting needs a login on the forge")?;
        let listed = self
            .listed_reactions(account, kind, number, subject)
            .await?;
        let own = listed.iter().find(|reaction| {
            reaction.content == content && reaction.login.eq_ignore_ascii_case(&login)
        });
        let endpoint = self
            .kind()
            .reactions_endpoint(self, kind, number, subject)?;
        Ok(match (own, change.remove) {
            (None, false) => Some(self.kind().add_reaction(endpoint, &content)?),
            (Some(own), true) => Some(self.kind().remove_reaction(endpoint, own)?),
            (Some(_), false) | (None, true) => None,
        })
    }

    /// The reactions on `subject` of item `number`, as the forge lists them.
    pub(crate) async fn listed_reactions(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        subject: Subject,
    ) -> Result<Vec<Listed>> {
        let endpoint = self
            .kind()
            .reactions_endpoint(self, kind, number, subject)?;
        let reactions = if self.kind().pages_reactions(subject) {
            self.pages(account, &endpoint).await?
        } else {
            self.whole_list(account, &endpoint).await?
        };
        reactions
            .iter()
            .map(|reaction| self.kind().listed_reaction(reaction))
            .collect()
    }
}

/// The item, its comments and its reviews' inline comments, in that order.
fn subjects(details: &Details) -> Vec<Subject> {
    std::iter::once(Subject::Item)
        .chain(comment::comments(details).map(|shown| shown.subject))
        .collect()
}

/// Give each of [`subjects`] its reactions, in the same order.
fn place(details: &mut Details, reactions: Vec<Vec<Reaction>>) {
    let mut reactions = reactions.into_iter();
    details.reactions = reactions.next().unwrap_or_default();
    let comments = details.comments.iter_mut().flatten();
    for (comment, reactions) in comments.zip(&mut reactions) {
        comment.reactions = reactions;
    }
    let review_comments = details
        .reviews
        .iter_mut()
        .flatten()
        .flat_map(|review| &mut review.comments);
    for (comment, reactions) in review_comments.zip(&mut reactions) {
        comment.reactions = reactions;
    }
}

/// `listed` counted by content, in the order each content was first used,
/// marking those `login`, if any, is among.
fn tally(listed: &[Listed], login: Option<&str>) -> Vec<Reaction> {
    let mut reactions: Vec<Reaction> = Vec::new();
    for reaction in listed {
        let own = login.is_some_and(|login| reaction.login.eq_ignore_ascii_case(login));
        match reactions
            .iter_mut()
            .find(|tallied| tallied.content == reaction.content)
        {
            Some(tallied) => {
                tallied.count += 1;
                tallied.reacted |= own;
            }
            None => reactions.push(Reaction {
                content: reaction.content.clone(),
                count: 1,
                reacted: own,
            }),
        }
    }
    reactions
}

#[cfg(test)]
mod tests;
