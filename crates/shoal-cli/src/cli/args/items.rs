//! Arguments of commands for the issues, PRs and CI runs linked to a space,
//! a workspace or chat.
use clap::{Args, Subcommand, ValueEnum};

use anyhow::{Context as _, Result, bail, ensure};

use crate::cli::args::space_arg::SpaceArg;
use crate::{
    forge::items::{
        link::{LinkKind, Selection},
        reference::ItemInput,
    },
    model::Relation,
    reviews::ReviewId,
};
use shoal_protocol::space_names::SpaceSelector;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ItemsCommand {
    /// Link an issue, PR, CI run or thread with a relation: `link 42 assigned`, `link ci 2765 related`.
    ///
    /// Assigned items drive completion and cleanup; opened and related items
    /// are recorded only. A CI run is opened or related, and watches report
    /// each time it finishes until the space is done. A thread you read is related, and its new posts
    /// reach the space: `link thread 3.2 related`.
    Link(LinkArgs),
    /// Unlink a relation's items, one kind, or a selected item:
    /// `unlink assigned`, `unlink pr 43 related`, `unlink thread 3.2`.
    Unlink(UnlinkArgs),
    /// Wait for activity on linked items, one kind, or an explicit item; `watch review` waits for a local review to end.
    #[command(group(clap::ArgGroup::new("watching_space").args(["space", "handed_over"])))]
    Watch(WatchArgs),
    /// Show linked items, one kind, or a selected issue, PR, CI run, review or thread: `view ci 2765`.
    ///
    /// Issues and PRs show their status and discussion, CI runs their jobs,
    /// `view review` the workspace's latest local review with its findings,
    /// and `view thread 3.2` a thread's posts.
    View(ViewArgs),
    /// Mark linked items, or the space when none are linked, ready for review.
    Ready(ReadyArgs),
}

#[derive(Debug, Args)]
pub struct LinkArgs {
    #[command(flatten)]
    pub items: RelationArgs,
    /// Assign the issue even while another space works it.
    #[arg(short = 'y', long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct UnlinkArgs {
    #[command(flatten)]
    pub items: RelationArgs,
}

#[derive(Debug, Args)]
#[command(mut_arg("kind_or_url", |arg| arg.value_parser(ItemWords::watched())))]
pub struct WatchArgs {
    #[command(flatten)]
    pub items: ItemArgs,
    /// The registered repository of the item number a chat without a
    /// repository watches, by number, name, ID, path or remote URL.
    #[arg(short = 'r', long, value_name = "REPOSITORY")]
    pub repo: Option<String>,
    /// Return no updates when the wait expires (1–3600 seconds); omitted means unbounded.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub timeout: Option<u64>,
    /// The workspace the wait of an earlier release names when an upgrade
    /// hands it over to this one: an item watch with `--resume`, a
    /// review watch with its arguments unchanged.
    #[arg(long = "workspace", hide = true, conflicts_with = "space")]
    pub handed_over: Option<SpaceSelector>,
    /// Continue a wait across a daemon restart, as the installed release
    /// does after an upgrade restarted the daemon.
    #[arg(long, hide = true, requires = "watching_space")]
    pub resume: bool,
}

#[derive(Debug, Args)]
pub struct ReadyArgs {
    #[command(flatten)]
    pub items: ItemArgs,
    /// Withdraw ready-for-review marks from the selected items.
    #[arg(long)]
    pub undo: bool,
    /// Return the PRs whose marks are withdrawn to draft, overriding [pr] draft_on_unready.
    #[arg(long, requires = "undo", overrides_with = "no_draft")]
    pub draft: bool,
    /// Leave the PRs' draft state unchanged, overriding [pr] draft_on_unready.
    #[arg(long, requires = "undo", overrides_with = "draft")]
    pub no_draft: bool,
}

#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("viewed_in").args(["space", "repo"])))]
#[command(mut_arg("kind_or_url", |arg| arg.value_parser(ItemWords::viewed())))]
pub struct ViewArgs {
    #[command(flatten)]
    pub items: ItemArgs,
    #[command(flatten)]
    pub repo: crate::cli::args::changes::TargetRepo,
    /// Leave out comments and reviews.
    #[arg(long)]
    pub no_comments: bool,
    /// Show only this failed check's log, where the forge reads job logs.
    #[arg(long, value_name = "NAME", conflicts_with = "job")]
    pub check: Option<String>,
    /// Show only the whole log of the CI run's job with this name or ID, in any state.
    #[arg(long, value_name = "NAME|ID")]
    pub job: Option<String>,
    /// Open the items in the browser instead.
    #[arg(long, conflicts_with_all = ["no_comments", "check", "job"])]
    pub web: bool,
}

#[derive(Debug, Args)]
pub struct RelationArgs {
    /// pr/issue/ci/thread, a number or URL, then assigned, opened or
    /// related; a thread is linked as related.
    #[arg(required = true, num_args = 1..=3, value_name = "[ITEM] RELATION")]
    pub args: Vec<String>,
    /// Space, a workspace or chat, to use; defaults to the current workspace or
    /// chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

impl RelationArgs {
    /// Split the trailing relation from the item selection before it.
    pub fn split(self) -> Result<(ItemArgs, Relation)> {
        let relation = self.relation()?;
        let mut args = self.args;
        args.pop();
        let mut items = args.into_iter();
        let items = ItemArgs {
            kind_or_url: items.next().as_deref().map(str::parse).transpose()?,
            item: items.next(),
            space: self.space,
        };
        Ok((items, relation))
    }

    pub fn relation(&self) -> Result<Relation> {
        let last = self.args.last().map_or("", String::as_str);
        Relation::from_str(last, false).map_err(|_| {
            anyhow::anyhow!("end with a relation: assigned, opened or related (got {last})")
        })
    }
}

/// What an item selection's first argument names.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemWord {
    /// The linked items of one kind, or the one the next argument names.
    Kind(LinkKind),
    /// The space's latest local review, or the one the next argument numbers.
    Review,
    /// The thread the next argument numbers.
    Thread,
    Item(ItemInput),
}

impl ItemWord {
    const REVIEW: &str = "review";
    const THREAD: &str = "thread";
}

impl std::str::FromStr for ItemWord {
    type Err = anyhow::Error;

    fn from_str(word: &str) -> Result<Self> {
        match word {
            Self::REVIEW => return Ok(Self::Review),
            Self::THREAD => return Ok(Self::Thread),
            _ => {}
        }
        Ok(
            match LinkKind::ALL.iter().find(|kind| kind.as_str() == word) {
                Some(kind) => Self::Kind(*kind),
                None => Self::Item(word.parse()?),
            },
        )
    }
}

#[derive(Debug, Args)]
pub struct ItemArgs {
    /// A kind to select, an issue or PR number, or an issue, PR or CI run
    /// URL.
    // `view` and `watch` replace the parser, which moves the argument last;
    // the index keeps it first.
    #[arg(index = 1, value_parser = ItemWords::items())]
    pub kind_or_url: Option<ItemWord>,
    /// Number or URL when a kind is supplied, a review's ID, or a thread's
    /// number.
    #[arg(index = 2, requires = "kind_or_url")]
    pub item: Option<String>,
    /// Space, a workspace or chat, to use; defaults to the current workspace or
    /// chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

fn item_word(word: &str) -> Result<ItemWord, String> {
    word.parse().map_err(|error| format!("{error:#}"))
}

/// Parses an item selection's first word, and offers the kinds a command
/// selects by, as completion and help list them.
#[derive(Clone)]
pub(in crate::cli::args) struct ItemWords {
    kinds: Vec<&'static str>,
}

impl ItemWords {
    /// The issue, PR and CI run kinds, which every item selection takes.
    pub(in crate::cli::args) fn items() -> Self {
        Self {
            kinds: LinkKind::ALL.iter().map(|kind| kind.as_str()).collect(),
        }
    }

    /// The item kinds and local reviews, which `watch` takes.
    fn watched() -> Self {
        let mut words = Self::items();
        words.kinds.push(ItemWord::REVIEW);
        words
    }

    /// The item kinds, local reviews and threads, which `view` takes.
    fn viewed() -> Self {
        let mut words = Self::watched();
        words.kinds.push(ItemWord::THREAD);
        words
    }

    /// Only the PR kind, for a command that acts on PRs alone.
    pub(in crate::cli::args) fn prs() -> Self {
        Self {
            kinds: vec![LinkKind::Pr.as_str()],
        }
    }
}

impl clap::builder::TypedValueParser for ItemWords {
    type Value = ItemWord;

    fn parse_ref(
        &self,
        command: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<ItemWord, clap::Error> {
        item_word.parse_ref(command, arg, value)
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        let kinds = self.kinds.iter().copied();
        Some(Box::new(kinds.map(clap::builder::PossibleValue::new)))
    }
}

impl ItemArgs {
    /// Whether the selection names CI runs, which no number alone does.
    pub fn selects_ci(&self) -> bool {
        matches!(self.kind_or_url, Some(ItemWord::Kind(LinkKind::Ci)))
    }

    /// Whether the selection names a local review, by its ID when it has
    /// one: `view review 17`.
    pub fn selects_review(&self) -> bool {
        matches!(self.kind_or_url, Some(ItemWord::Review))
    }

    /// Whether the selection names a thread: `view thread 3.2`.
    pub fn selects_thread(&self) -> bool {
        matches!(self.kind_or_url, Some(ItemWord::Thread))
    }

    pub fn thread_number(&self) -> Result<shoal_protocol::threads::ThreadNumber> {
        (self.item.as_deref())
            .context("name the thread: view thread <S.N>")?
            .parse()
    }

    pub fn review_id(&self) -> Result<Option<ReviewId>> {
        self.item.as_deref().map(str::parse).transpose()
    }

    /// The issues, PRs or CI runs the arguments select, where a URL gives
    /// its kind and a bare number leaves it open.
    pub fn selection(&self) -> Result<Selection> {
        let input = self.item.as_deref().map(str::parse).transpose()?;
        Ok(match (&self.kind_or_url, input) {
            (None, _) => Selection::default(),
            (Some(ItemWord::Kind(kind)), input) => {
                ensure!(
                    input
                        .as_ref()
                        .and_then(ItemInput::kind)
                        .is_none_or(|named| named == *kind),
                    "link does not match the selected item kind"
                );
                Selection {
                    kind: Some(*kind),
                    input,
                }
            }
            (Some(ItemWord::Item(item)), None) => Selection {
                kind: item.kind(),
                input: Some(item.clone()),
            },
            (Some(ItemWord::Item(_)), Some(_)) => {
                bail!("use a number or URL, or pr/issue/ci followed by one")
            }
            (Some(ItemWord::Review), _) => bail!("a review is not an issue, PR or CI run"),
            (Some(ItemWord::Thread), _) => bail!("a thread is not an issue, PR or CI run"),
        })
    }
}

#[cfg(test)]
mod tests;
