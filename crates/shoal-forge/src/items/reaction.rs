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
use shoal_forge_types::items::action::same_user;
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

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait ReactionShapes {
    fn reactions_endpoint(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        subject: Subject,
    ) -> Result<String>;

    fn listed_reaction(&self, reaction: &Value) -> Result<Listed>;

    fn add_reaction(&self, endpoint: String, content: &str) -> Result<Request>;
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Reactions: ReactionShapes {
    fn pages_reactions(&self, _subject: Subject) -> bool {
        true
    }

    fn reaction_content(&self, name: &str) -> String {
        name.to_owned()
    }

    fn remove_reaction(&self, endpoint: String, own: &Listed) -> Result<Request>;

    async fn allowed_reactions(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
    ) -> Result<AllowedReactions> {
        Ok(AllowedReactions::github(false))
    }
}

const CONCURRENT_READS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Subject {
    Item,
    Comment(CommentId),
    ReviewComment(CommentId),
}

impl Subject {
    /// The comment the subject is, none for the item itself.
    pub(crate) fn comment(self) -> Option<CommentId> {
        match self {
            Self::Item => None,
            Self::Comment(id) | Self::ReviewComment(id) => Some(id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub id: Value,
    pub content: String,
    pub login: String,
}

impl Listed {
    pub(crate) fn number(&self) -> Result<u64> {
        self.id
            .as_u64()
            .context("the forge did not report the reaction's ID")
    }
}

#[shoal_forge_derive::extension(pub(crate) ReactionRequests)]
impl ForgeRepo {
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

    pub(crate) async fn react(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        change: &ReactionChange,
    ) -> Result<Acted> {
        let item = self.read(account, kind, number).await?.item;
        let subject = match change.post {
            1 => Subject::Item,
            post => self.find_post(account, kind, number, post).await?.subject,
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
        let own = listed
            .iter()
            .find(|reaction| reaction.content == content && same_user(&reaction.login, &login));
        let endpoint = self
            .kind()
            .reactions_endpoint(self, kind, number, subject)?;
        Ok(match (own, change.remove) {
            (None, false) => Some(self.kind().add_reaction(endpoint, &content)?),
            (Some(own), true) => Some(self.kind().remove_reaction(endpoint, own)?),
            (Some(_), false) | (None, true) => None,
        })
    }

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

fn subjects(details: &Details) -> Vec<Subject> {
    std::iter::once(Subject::Item)
        .chain(comment::comment_subjects(details))
        .collect()
}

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

fn tally(listed: &[Listed], login: Option<&str>) -> Vec<Reaction> {
    let mut reactions: Vec<Reaction> = Vec::new();
    for reaction in listed {
        let own = login.is_some_and(|login| same_user(&reaction.login, login));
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
