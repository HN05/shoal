use clap::Args;
use shoal_protocol::{item_numbers::ItemNumber, threads::ThreadNumber};
use shoal_selectors::{
    Conversation, Kind, Position, PostItem, RepositoryItem, Selector, SpaceItem,
};

use std::path::PathBuf;

use crate::cli::args::{
    ConfirmationArgs, changes::AttachArgs, items::NamedItem, space_arg::SpaceArg,
    threads::OutcomeData,
};
use crate::forge::items::{
    link::LinkKind,
    reference::{ItemInput, ItemRef},
};
use shoal_protocol::threads::OutcomeKind;

/// A conversation, or one of its posts, as the conversation verbs name it.
#[derive(Debug, Clone, PartialEq)]
pub enum ConversationArg {
    Thread(ThreadNumber),
    ThreadPost { thread: ThreadNumber, post: u32 },
    Item(NamedItem),
    ItemPost { item: NamedItem, post: u32 },
}

const CONVERSATIONS: Position = Position::of(&[Kind::Thread, Kind::Post, Kind::Issue, Kind::Pr]);

pub(in crate::cli) fn conversation_arg(input: &str) -> Result<ConversationArg, String> {
    if crate::forge::IssueInput::parse(input) == crate::forge::IssueInput::Url {
        return item_url(input);
    }
    let selector = (CONVERSATIONS.parse(input)).map_err(|refusal| refusal.to_string())?;
    Ok(match selector {
        Selector::Thread(item) => ConversationArg::Thread(thread_number(item)),
        Selector::Issue(item) => ConversationArg::Item(named(LinkKind::Issue, item)),
        Selector::Pr(item) => ConversationArg::Item(named(LinkKind::Pr, item)),
        Selector::Post(PostItem {
            conversation,
            number: post,
        }) => match conversation {
            Conversation::Thread(item) => ConversationArg::ThreadPost {
                thread: thread_number(item),
                post,
            },
            Conversation::Issue(item) => ConversationArg::ItemPost {
                item: named(LinkKind::Issue, item),
                post,
            },
            Conversation::Pr(item) => ConversationArg::ItemPost {
                item: named(LinkKind::Pr, item),
                post,
            },
        },
        other => {
            return Err(format!(
                "{other} is not a conversation: name a thread, issue or PR, or one of its posts"
            ));
        }
    })
}

fn item_url(input: &str) -> Result<ConversationArg, String> {
    let url: ItemRef = input
        .parse()
        .map_err(|error: anyhow::Error| error.to_string())?;
    match url.kind() {
        LinkKind::Issue | LinkKind::Pr => Ok(ConversationArg::Item(NamedItem {
            kind: url.kind(),
            input: ItemInput::Url(url),
            repository: None,
        })),
        kind => Err(format!(
            "{input} is a {}, which is not a conversation: name an issue or PR",
            kind.noun()
        )),
    }
}

fn thread_number(item: SpaceItem) -> ThreadNumber {
    match item.space {
        Some(space) => ThreadNumber::Full(ItemNumber {
            space,
            item: item.number,
        }),
        None => ThreadNumber::Own(item.number),
    }
}

fn named(kind: LinkKind, item: RepositoryItem) -> NamedItem {
    NamedItem {
        kind,
        input: ItemInput::Number(item.number),
        repository: item.repository,
    }
}

#[derive(Debug, Args)]
pub struct ResolveArgs {
    /// Thread, such as s3/t2 or t2 for one of your own space, or a PR's
    /// review comment, such as pr42/post5, whose review thread to
    /// resolve.
    #[arg(value_parser = conversation_arg)]
    pub conversation: ConversationArg,
    /// Space, a workspace or chat, whose repository an issue's or PR's
    /// selector names; defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    /// A thread's outcome: answered (a question), done (a request),
    /// fixed, false-positive, wont-fix or deferred (a review's finding),
    /// duplicate or withdrawn.
    pub outcome: Option<OutcomeKind>,
    #[command(flatten)]
    pub data: OutcomeData,
    /// Reopen a resolved thread, or unresolve a review thread.
    #[arg(long, conflicts_with_all = ["outcome", "of", "reason", "issue"])]
    pub undo: bool,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}

#[derive(Debug, Args)]
pub struct AmendArgs {
    /// Post you wrote, such as s3/t2/post3 or t2/post3 in a thread of
    /// your own space, or an issue's or PR's comment, such as i42/post2.
    #[arg(value_parser = conversation_arg)]
    pub post: ConversationArg,
    /// The post's new text, such as "Use port 8081".
    #[arg(id = "new_text", value_name = "TEXT")]
    pub text: Option<String>,
    /// Read the new text from a file.
    #[arg(long, value_name = "PATH", conflicts_with = "new_text")]
    pub body_file: Option<PathBuf>,
    #[command(flatten)]
    pub files: AttachArgs,
    /// Space, a workspace or chat, whose repository an issue's or PR's
    /// selector names; defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

#[derive(Debug, Args)]
pub struct ReactArgs {
    /// Post to react to, such as s3/t2/post3 or t2/post3 in a thread of
    /// your own space, an issue's or PR's comment, such as pr42/post5,
    /// or an issue or PR itself, such as pr42.
    #[arg(value_parser = conversation_arg)]
    pub post: ConversationArg,
    /// Reaction: +1, -1, laugh, hooray, confused, heart, rocket or eyes,
    /// or on an issue or PR a name its forge has.
    #[arg(allow_negative_numbers = true)]
    pub reaction: String,
    /// Remove your reaction.
    #[arg(long)]
    pub remove: bool,
    /// Space, a workspace or chat, whose repository an issue's or PR's
    /// selector names; defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

#[cfg(test)]
mod tests;
