use clap::{Args, Subcommand, ValueEnum};

use anyhow::{Result, bail};

use crate::cli::args::space_arg::SpaceArg;
use crate::{
    forge::items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
    model::Relation,
};
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::view_rows::Layout;
use shoal_protocol::watches::WatchedChange;
use shoal_protocol::{space_names::SpaceSelector, threads::ThreadNumber};
use shoal_selectors::{
    Current, Entities, Kind, Path, Position, Property, Query, Refusal, Selector,
};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ItemsCommand {
    /// Link an issue, PR, CI run or thread with a relation: `link i42 assigned`, `link ci2765 related`.
    ///
    /// Assigned items drive completion and cleanup; opened and related items
    /// are recorded only. A CI run is opened or related, and watches report
    /// each time it finishes until the space is done. A thread you read is related, and its new posts
    /// reach the space: `link s3/t2 related`.
    Link(LinkArgs),
    /// Unlink a relation's items, one kind, or a selected item:
    /// `unlink assigned`, `unlink pr43 related`, `unlink s3/t2`.
    Unlink(UnlinkArgs),
    /// Wait for activity on linked items, one kind, such as `watch pr`, or one item; `watch review` waits for a local review to end.
    ///
    /// With --save, `watch s21/pr` instead saves a watch of the paths and
    /// returns. Shoal alerts the space, or you outside any, when entities
    /// come to the paths, leave them or change, until `unwatch` ends the
    /// watch.
    #[command(group(clap::ArgGroup::new("watching_space").args(["space", "handed_over"])))]
    Watch(WatchArgs),
    /// End saved watches, such as `unwatch s21/pr`, which `view watches` lists.
    Unwatch(UnwatchArgs),
    /// Show linked items, one kind, or a selected issue, PR, CI run, review or thread: `view ci2765`.
    ///
    /// Issues and PRs show their status and discussion, CI runs their jobs,
    /// `view review` the workspace's latest local review with its findings,
    /// and `view s3/t2` a thread's posts. `view watches` lists the saved
    /// watches.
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
#[command(mut_arg("item", |arg| arg.value_parser(ItemWords::watched())))]
pub struct WatchArgs {
    #[command(flatten)]
    pub items: ItemArgs,
    /// The registered repository of the item number a space without
    /// a repository watches, by number, name, ID, path or remote
    /// URL.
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
    /// Save a watch of the paths, such as pr42, s21/pr, s12/progress or
    /// 'm[memory/free<10GiB]', and return. A later release saves without this
    /// flag, once `wait` replaces the waiting that `watch` does without it.
    // i5656 removes the flag.
    #[arg(long, requires = "item", conflicts_with_all = ["timeout", "repo", "handed_over", "resume"])]
    pub save: bool,
    /// What the saved watch tells of; all of them by default.
    #[arg(long, value_delimiter = ',', value_name = "CHANGES", requires = "save")]
    pub on: Vec<WatchedChange>,
    /// More paths to save watches of.
    #[arg(index = 2, value_name = "PATH", value_parser = more_paths, requires = "save")]
    pub more: Vec<MorePaths>,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(ItemWords::watched()).required(true)))]
pub struct UnwatchArgs {
    #[command(flatten)]
    pub items: ItemArgs,
    /// More paths whose watches to end.
    #[arg(index = 2, value_name = "PATH", value_parser = more_paths)]
    pub more: Vec<MorePaths>,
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
#[command(mut_arg("item", |arg| arg.value_parser(ItemWords::viewed())))]
#[command(after_long_help = properties_help())]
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
    /// Describe what each path names instead: its properties with their
    /// types and units, sections, steps, filters and the commands that
    /// take it. It reads no entity.
    #[arg(long, conflicts_with_all = [
        "no_comments", "check", "job", "web", "summary", "full", "pick", "live",
        "limit", "after",
    ])]
    pub schema: bool,
    /// Open the items in the browser instead.
    #[arg(long, conflicts_with_all = ["no_comments", "check", "job"])]
    pub web: bool,
    #[command(flatten)]
    pub layout: LayoutArgs,
    /// Pick one of the entities on a terminal, which previews each, and show it.
    #[arg(long, conflicts_with_all = ["summary", "full", "check", "job", "web", "limit", "after"])]
    pub pick: bool,
    /// Keep the view current until the command ends. With --json, print a
    /// line per change.
    #[arg(long, conflicts_with_all = ["pick", "check", "job", "web"])]
    pub live: bool,
    /// Show at most this many entities, or, of one entity's section, log
    /// entries or diff files.
    #[arg(long)]
    pub limit: Option<u32>,
    /// Show a section's diff from the file after this path on, or a set
    /// from the entity after this selector on.
    #[arg(long, value_name = "PATH|SELECTOR")]
    pub after: Option<String>,
    /// More paths, which join the first on each entity, as in
    /// view m/name m/memory/free.
    #[arg(index = 2, value_name = "PATH", value_parser = more_paths)]
    pub more: Vec<MorePaths>,
}

// How much of each entity `view` shows. A doc comment here would become the
// description of `view`.
#[derive(Debug, Default, Args)]
pub struct LayoutArgs {
    /// Show a line per entity and per section.
    #[arg(long, conflicts_with_all = ["full", "no_comments", "check", "job", "web"])]
    pub summary: bool,
    /// Show the details of every entity, not a line for each of several.
    #[arg(long, conflicts_with_all = ["check", "job", "web"])]
    pub full: bool,
}

impl ViewArgs {
    /// The flag given that takes every item as the paths that reach it, a
    /// thread or a review too.
    pub fn paths_flag(&self) -> Option<&'static str> {
        [
            (self.pick, "--pick"),
            (self.live, "--live"),
            (self.layout.summary, "--summary"),
        ]
        .into_iter()
        .find_map(|(given, flag)| given.then_some(flag))
    }
}

impl LayoutArgs {
    pub fn layout(&self) -> Layout {
        match (self.summary, self.full) {
            (true, _) => Layout::Summary,
            (_, true) => Layout::Full,
            _ => Layout::Fitting,
        }
    }
}

/// The properties a path names of each kind, as the table that parses
/// paths holds them.
fn properties_help() -> String {
    let mut help = String::from("Properties:");
    for kind in Kind::ALL {
        let paths: Vec<String> = (Property::of(kind).iter())
            .map(|property| property.path())
            .collect();
        help.push_str(&format!("\n  {:<7} {}", kind.prefix(), paths.join(", ")));
    }
    help
}

/// The paths one more argument of `view` spells.
#[derive(Debug, Clone, PartialEq)]
pub struct MorePaths(pub Vec<Path>);

fn more_paths(word: &str) -> Result<MorePaths, Refusal> {
    Path::parse_all(word).map(MorePaths)
}

#[derive(Debug, Args)]
pub struct RelationArgs {
    /// An item's selector or URL, such as i42, pr12, ci2765, r12/pr42 or
    /// s3/t2, or a kind's prefix alone; then assigned, opened or related. A
    /// thread is linked as related.
    #[arg(required = true, num_args = 1..=2, value_name = "[ITEM] RELATION")]
    pub args: Vec<String>,
    /// Space to use; defaults to the current space, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

impl RelationArgs {
    pub fn split(self) -> Result<(ItemArgs, Relation)> {
        let relation = self.relation()?;
        let item = match self.args.as_slice() {
            [item, _] => Some(ItemWords::linked().word(item)?),
            _ => None,
        };
        let items = ItemArgs {
            item,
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

#[derive(Debug, Clone, PartialEq)]
pub enum ItemWord {
    Labels(Option<String>),
    /// The saved watches.
    Watches,
    /// The linked items of one kind: its prefix alone, such as `pr`.
    Kind(LinkKind),
    /// The space's latest local review, `review`, or a workspace's review
    /// that its selector names, such as `s3/review2`.
    Review(Option<Selector>),
    Thread(ThreadNumber),
    Item(NamedItem),
    /// The current entity of a kind the argument takes, `pr.`, which the
    /// daemon resolves.
    Current(Current),
    /// What paths name that no item is: the overview of an entity of a
    /// kind no item is, such as `s12`, one section of an entity, such as
    /// `pr42/diff`, a set, such as `s:blocked`, or properties, such as
    /// `m/name,state`.
    Paths(Vec<Path>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedItem {
    pub kind: LinkKind,
    pub input: ItemInput,
    /// The repository a selector names before the item, as in `r12/pr42`;
    /// none for the repository the command acts in, or a URL.
    pub repository: Option<RepositoryNumber>,
}

impl NamedItem {
    pub fn selector(&self) -> Option<Selector> {
        let ItemInput::Number(number) = self.input else {
            return None;
        };
        Some(self.kind.item_selector(shoal_selectors::RepositoryItem {
            repository: self.repository,
            number,
        }))
    }
}

impl ItemWord {
    const REVIEW: &str = "review";
}

impl From<ItemRef> for ItemWord {
    fn from(url: ItemRef) -> Self {
        Self::Item(NamedItem {
            kind: url.kind(),
            input: ItemInput::Url(url),
            repository: None,
        })
    }
}

/// Text names what `view` takes, the most of any command.
impl std::str::FromStr for ItemWord {
    type Err = anyhow::Error;

    fn from_str(word: &str) -> Result<Self> {
        ItemWords::viewed().word(word)
    }
}

#[derive(Debug, Args)]
pub struct ItemArgs {
    /// An item's selector or URL, such as i42, pr12, ci2765 or r12/pr42,
    /// or a kind's prefix alone, such as pr, for every linked item of it.
    // `view` and `watch` replace the parser, which moves the argument last;
    // the index keeps it first.
    #[arg(index = 1, value_parser = ItemWords::items())]
    pub item: Option<ItemWord>,
    /// Space to use; defaults to the current space, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

/// Parses an item argument, and offers the kinds a command takes alone,
/// as completion and help list them.
#[derive(Clone)]
pub(in crate::cli::args) struct ItemWords {
    kinds: &'static [LinkKind],
    position: Position,
    review: bool,
    paths: bool,
    /// Whether it takes `labels` and `watches`, which no path names.
    listings: bool,
}

const ITEMS: &[LinkKind] = &[LinkKind::Issue, LinkKind::Pr, LinkKind::Ci];

impl ItemWords {
    /// Issues, PRs and CI runs, which every item argument takes.
    pub(in crate::cli::args) fn items() -> Self {
        Self {
            kinds: ITEMS,
            position: Position::of(&[Kind::Issue, Kind::Pr, Kind::Ci]),
            review: false,
            paths: false,
            listings: false,
        }
    }

    /// The items and threads, which `link` and `unlink` take.
    fn linked() -> Self {
        Self {
            position: Position::of(&[Kind::Issue, Kind::Pr, Kind::Ci, Kind::Thread]),
            ..Self::items()
        }
    }

    /// The items and local reviews, which `watch` waits for, and the
    /// paths it saves.
    fn watched() -> Self {
        Self {
            review: true,
            paths: true,
            ..Self::linked()
        }
    }

    /// The items, local reviews and threads, which `view` takes, and the
    /// overview or a section of any entity.
    fn viewed() -> Self {
        Self {
            review: true,
            paths: true,
            listings: true,
            ..Self::linked()
        }
    }

    /// Only PRs, for a command that acts on PRs alone, where a bare number
    /// is a PR's.
    pub(in crate::cli::args) fn prs() -> Self {
        Self {
            kinds: &[LinkKind::Pr],
            position: Position::of(&[Kind::Pr]),
            review: false,
            paths: false,
            listings: false,
        }
    }

    fn word(&self, word: &str) -> Result<ItemWord> {
        if let Some(kind) = self.kinds.iter().find(|kind| prefix(**kind) == word) {
            return Ok(ItemWord::Kind(*kind));
        }
        if self.review
            && let Some(review) = local_review(word)
        {
            return Ok(ItemWord::Review(review));
        }
        if crate::forge::IssueInput::parse(word) == crate::forge::IssueInput::Url {
            let url: ItemRef = word.parse()?;
            if !self.kinds.contains(&url.kind()) {
                bail!(
                    "{word} is a {}, which this command does not take",
                    url.kind().noun()
                );
            }
            return Ok(url.into());
        }
        if self.listings && word == "labels" {
            return Ok(ItemWord::Labels(None));
        }
        if self.listings && word == "watches" {
            return Ok(ItemWord::Watches);
        }
        if self.listings
            && let Some(target) = word.strip_suffix("/labels").filter(|s| !s.is_empty())
            && names_entities(target)
        {
            return Ok(ItemWord::Labels(Some(target.to_owned())));
        }
        if self.paths
            && let Some(paths) = paths(word)?
        {
            return Ok(ItemWord::Paths(paths));
        }
        if let Some(current) = self.position.parse_current(word) {
            return Ok(ItemWord::Current(current?));
        }
        let named = |kind, item: shoal_selectors::RepositoryItem| {
            ItemWord::Item(NamedItem {
                kind,
                input: ItemInput::Number(item.number),
                repository: item.repository,
            })
        };
        Ok(match self.position.parse(word)? {
            Selector::Issue(item) => named(LinkKind::Issue, item),
            Selector::Pr(item) => named(LinkKind::Pr, item),
            Selector::Ci(item) => named(LinkKind::Ci, item),
            Selector::Thread(item) => ItemWord::Thread(match item.space {
                Some(space) => ThreadNumber::Full(shoal_protocol::item_numbers::ItemNumber {
                    space,
                    item: item.number,
                }),
                None => ThreadNumber::Own(item.number),
            }),
            other => bail!("this command does not support {other}"),
        })
    }
}

/// The review `word` names among the workspaces' own: `review` for the
/// latest, or a selector such as `s3/review2`. A PR's review on its forge
/// is left to the other parsers.
fn local_review(word: &str) -> Option<Option<Selector>> {
    if word == ItemWord::REVIEW {
        return Some(None);
    }
    match Selector::parse(word) {
        Ok(
            selector @ Selector::Review(shoal_selectors::ReviewItem {
                reviewed: shoal_selectors::Reviewed::Space(_),
                ..
            }),
        ) => Some(Some(selector)),
        _ => None,
    }
}

/// Whether `target` names entities, whose labels `target/labels` shows,
/// rather than a section, after which `labels` names an entry.
fn names_entities(target: &str) -> bool {
    Path::parse_all(target).map_or(true, |paths| paths.iter().all(|path| path.member.is_none()))
}

/// The paths `word` names that no item argument takes. A step, a filter, a
/// member, an entry or a condition that does not read is refused; other
/// text is left to the item parser.
fn paths(word: &str) -> Result<Option<Vec<Path>>> {
    let paths = match Path::parse_all(word) {
        Ok(paths) => paths,
        Err(
            refusal @ (Refusal::Step { .. }
            | Refusal::Filter { .. }
            | Refusal::FilteredOwner(_)
            | Refusal::Hierarchy { .. }
            | Refusal::Member { .. }
            | Refusal::Beyond { .. }
            | Refusal::Entry { .. }
            | Refusal::Lease { .. }
            | Refusal::MachineLeaseValue { .. }
            | Refusal::Predicate { .. }
            | Refusal::Condition { .. }
            | Refusal::Mixed { .. }),
        ) => return Err(refusal.into()),
        Err(_) => return Ok(None),
    };
    let item = |path: &Path| {
        path.member.is_none()
            && match &path.entities {
                Entities::Query(Query::One(selector)) => matches!(
                    selector.kind(),
                    Kind::Issue | Kind::Pr | Kind::Ci | Kind::Thread
                ),
                Entities::Current(current) => *current == Current::Pr,
                Entities::Query(Query::Set(_)) | Entities::Acting => false,
            }
    };
    Ok(match paths.as_slice() {
        [one] if item(one) => None,
        _ => Some(paths),
    })
}

fn prefix(kind: LinkKind) -> &'static str {
    kind.selector_kind().prefix()
}

impl clap::builder::TypedValueParser for ItemWords {
    type Value = ItemWord;

    fn parse_ref(
        &self,
        command: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<ItemWord, clap::Error> {
        let text = value.to_str().ok_or_else(|| {
            clap::Error::new(clap::error::ErrorKind::InvalidUtf8).with_cmd(command)
        })?;
        self.word(text).map_err(|error| {
            let arg = arg.map_or_else(String::new, ToString::to_string);
            let message = format!("invalid value '{text}' for '{arg}': {error:#}\n");
            clap::Error::raw(clap::error::ErrorKind::ValueValidation, message).with_cmd(command)
        })
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        let kinds = self.kinds.iter().map(|kind| prefix(*kind));
        let review = self.review.then_some(ItemWord::REVIEW);
        Some(Box::new(
            kinds.chain(review).map(clap::builder::PossibleValue::new),
        ))
    }
}

impl ItemArgs {
    pub fn selects_ci(&self) -> bool {
        match &self.item {
            Some(ItemWord::Kind(kind)) => *kind == LinkKind::Ci,
            Some(ItemWord::Item(item)) => item.kind == LinkKind::Ci,
            _ => false,
        }
    }

    pub fn review(&self) -> Option<Option<Selector>> {
        match &self.item {
            Some(ItemWord::Review(review)) => Some(*review),
            _ => None,
        }
    }

    /// The thread it names: `view s3/t2`.
    pub fn thread(&self) -> Option<ThreadNumber> {
        match &self.item {
            Some(ItemWord::Thread(number)) => Some(*number),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
