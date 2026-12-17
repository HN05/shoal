//! What one sync pass carries between a finding and its forge thread,
//! decided from what each side holds and what the link recorded.
use shoal_protocol::threads::{MAX_POST_LEN, Post, Thread};

use super::records::StoredLink;
use crate::forge::{activity::view::ReviewComment, items::action::same_user, numbers::CommentId};

/// What a sync pass does for one finding.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Steps {
    /// The forge comments to post in the finding, oldest first.
    pub imports: Vec<Imported>,
    /// The finding's posts to reply with in the forge thread, by number.
    pub replies: Vec<(u32, String)>,
    pub settle: Option<Settle>,
}

/// A forge comment that goes into the finding.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Imported {
    pub comment: CommentId,
    pub text: String,
}

/// How a pass brings the two sides' resolution together.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settle {
    /// Settle the open finding, which `by` resolved on the forge.
    Dismiss { by: String },
    /// Reopen the settled finding, whose forge thread someone reopened.
    Reopen,
    /// Resolve the forge thread, or reopen it.
    Resolve(bool),
    /// Record the forge thread's state, which asks nothing of either side.
    Record(bool),
}

/// The steps that carry what is new on each side of `link`, whose forge
/// thread starts with the comment `first`, to the other: the `comments` of
/// that thread by anyone but `agent`, the account Shoal posts as, and the
/// posts of `finding` the forge lacks, and the resolution either side
/// changed. A forge that `resolves` no threads through its API keeps its
/// threads as people leave them. A settled finding takes no post until it
/// reopens, so its new comments wait.
pub(crate) fn decide(
    (link, first): (&StoredLink, CommentId),
    finding: &Thread,
    comments: &[&ReviewComment],
    (agent, resolves): (&str, bool),
) -> Steps {
    let forge_resolved = comments
        .iter()
        .any(|comment| comment.resolved == Some(true));
    let opening = comments.iter().find(|comment| comment.id == first);
    let resolver = opening.and_then(|comment| comment.resolver.as_deref());
    let settle = settle(
        link.resolved,
        (finding.is_open(), forge_resolved),
        resolver,
        (agent, resolves),
    );
    let takes_posts = finding.is_open() || settle == Some(Settle::Reopen);
    let mut new: Vec<&&ReviewComment> = (comments.iter())
        .filter(|comment| comment.id != first && !same_user(&comment.author, agent))
        .filter(|comment| !link.imported.contains(&comment.id) && takes_posts)
        .collect();
    new.sort_by_key(|comment| comment.id);
    let imports = (new.into_iter())
        .map(|comment| Imported {
            comment: comment.id,
            text: imported_text(&comment.author, &comment.body),
        })
        .collect();
    let replies = (super::uncarried(link, finding).into_iter())
        .map(|post| (post.number, reply(post)))
        .collect();
    Steps {
        imports,
        replies,
        settle,
    }
}

/// A forge comment by `author` as a post takes it: lines without other
/// control characters, cut to the length of a post.
pub(crate) fn imported_text(author: &str, body: &str) -> String {
    let body: String = (body.replace("\r\n", "\n").chars())
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .collect();
    let text = format!("**{author}** on the forge:\n\n{body}");
    if text.len() <= MAX_POST_LEN {
        return text;
    }
    let cut = "\n\n(cut; the forge holds the rest)";
    let mut end = MAX_POST_LEN - cut.len();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{cut}", &text[..end])
}

/// How the resolution sides meet, from the forge thread's state the link
/// `recorded`, and whether the finding is `open` and the forge thread
/// `resolved` now, by `resolver` where the forge says.
fn settle(
    recorded: bool,
    (open, resolved): (bool, bool),
    resolver: Option<&str>,
    (agent, resolves): (&str, bool),
) -> Option<Settle> {
    match (open, resolved, recorded) {
        (true, true, false) => match resolver {
            // Shoal's own resolve, through `shoal resolve`, dismisses nothing.
            Some(login) if same_user(login, agent) => None,
            resolver => Some(Settle::Dismiss {
                by: resolver.unwrap_or("someone").to_owned(),
            }),
        },
        (true, true, true) if resolves => Some(Settle::Resolve(false)),
        (false, false, false) if resolves => Some(Settle::Resolve(true)),
        (false, false, true) => Some(Settle::Reopen),
        (_, resolved, recorded) if resolved != recorded => Some(Settle::Record(resolved)),
        _ => None,
    }
}

/// `post` as a reply in the forge thread, naming who posted it.
fn reply(post: &Post) -> String {
    format!("**{}**: {}", post.author(), post.post.text)
}

#[cfg(test)]
mod tests;
