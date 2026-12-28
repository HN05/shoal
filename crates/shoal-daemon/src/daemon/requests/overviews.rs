//! The daemon's answers to [`OverviewMethod`] requests: what `view` shows.
use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::{Result, bail};
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::{Entity, Page};
use shoal_protocol::protocol::{ErrorCode, RemoteError};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_protocol::sections::{
    Content, Overview, SectionSummary, Services, SpaceFields, SpaceSections, Summary,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{
    Conversation, Entities, Kind, Path, PostItem, Query, Reader, RepositoryItem, ReviewItem,
    Reviewed, Section, Selector,
};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, Operation, OverviewMethod};

mod catalog_sections;
mod forge_sections;
pub(super) mod labels;
mod lease_sections;
mod machine_sections;
mod space_elsewhere;
mod space_sections;
mod thread_sections;

use forge_sections::ForgeReads;
use lease_sections::LeaseReads;
use machine_sections::MachineReads;
use space_elsewhere::SpaceElsewhere;
use space_sections::SpaceReads;
use thread_sections::ThreadReads;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: OverviewMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        OverviewMethod::ViewLabels {
            query,
            space,
            directory,
        } => {
            let context = super::label_context::resolve(
                manager,
                caller,
                space.as_ref(),
                directory.as_deref(),
            )
            .await?;
            Body::EntityLabels(labels::query(manager, caller, context.as_ref(), query).await?)
        }
        OverviewMethod::ViewRows {
            paths,
            space,
            repository,
            layout,
            page,
        } => {
            let paths = match repository {
                Some(repository) => {
                    let number = registered_number(manager, repository).await?;
                    (paths.into_iter())
                        .map(|path| path_in(path, number))
                        .collect::<Result<Vec<_>>>()?
                }
                None => paths,
            };
            let context = super::spaces::resolution_context(manager, caller, space.as_ref());
            let context = context.await?;
            let viewing = shoal_resolver::Viewing {
                paths: &paths,
                layout,
                page: &page,
            };
            let rows = shoal_resolver::view_rows(&**manager, caller, context.as_ref(), viewing);
            Body::ViewRows(Box::new(rows.await?))
        }
        OverviewMethod::ViewOverview {
            selector,
            space,
            repository,
        } => {
            let selector = in_repository(manager, selector, repository).await?;
            let context = super::spaces::resolution_context(manager, caller, space.as_ref());
            let context = context.await?;
            let overview = overview(manager, caller, context.as_ref(), selector);
            Body::Overview(Box::new(overview.await?))
        }
        OverviewMethod::ViewSection {
            selector,
            section,
            entry,
            space,
            repository,
            limit,
            after,
        } => {
            let selector = in_repository(manager, selector, repository).await?;
            let context = super::spaces::resolution_context(manager, caller, space.as_ref());
            let context = context.await?;
            let reads = Reads::of(manager, caller, context.as_ref(), selector).await?;
            let page = SectionPage {
                limit,
                after,
                services: Services::Listed,
                entry: entry.clone(),
            };
            let content = reads.section(section, &page).await?;
            let content = match entry {
                Some(name) => (content.entry(&name))
                    .map_err(|held| missing_entry(selector, section, &name, &held))?,
                None => content,
            };
            Body::Section(Box::new(content))
        }
        OverviewMethod::ReadSpaceSections { space } => {
            let (fields, sections) = SpaceReads::new(manager, caller, &space)
                .read_every()
                .await?;
            Body::SpaceSections(Box::new(SpaceSections {
                fields: fields.map(Box::new),
                sections,
            }))
        }
        OverviewMethod::ReadSpaceSection {
            space,
            section,
            entry,
            limit,
            after,
            services,
        } => {
            let reads = SpaceReads::new(manager, caller, &space);
            let page = SectionPage {
                limit,
                after,
                services,
                entry,
            };
            Body::Section(Box::new(reads.section(section, &page).await?))
        }
        OverviewMethod::ReadMachineLeases { only, services } => {
            let reads = LeaseReads::new(manager, caller);
            let leases = reads.machine(only, services).await?;
            Body::Section(Box::new(Content::MachineLeases(Box::new(leases))))
        }
        OverviewMethod::AwaitCommit { after } => {
            let mut last = manager.store.watch_log();
            return Ok(Answer::wait(async move {
                let last = last.wait_for(|&last| Some(last) != after).await?;
                Ok(Body::Commit(*last))
            }));
        }
    }))
}

/// The section `section` of the entity `selector` names whole, as `caller`
/// reads it: at most `limit` entries of a log, and containers without their
/// services.
pub(in crate::daemon) async fn section(
    manager: &Arc<Manager>,
    caller: &Caller,
    selector: Selector,
    section: Section,
    limit: Option<u32>,
) -> Result<Content> {
    let reads = Reads::of(manager, caller, None, selector).await?;
    let page = SectionPage {
        limit,
        after: None,
        services: Services::Skipped,
        entry: None,
    };
    reads.section(section, &page).await
}

/// How many entries a refusal of a missing one names.
const NAMED_ENTRIES: usize = 20;

fn missing_entry(selector: Selector, section: Section, name: &str, held: &[String]) -> Refusal {
    let whole = format!("{selector}/{section}");
    let held = match held {
        [] => "it holds none".to_owned(),
        held if held.len() <= NAMED_ENTRIES => format!("it holds {}", held.join(", ")),
        held => format!(
            "it holds {} and {} more, which `shoal view {whole}` lists",
            held[..NAMED_ENTRIES].join(", "),
            held.len() - NAMED_ENTRIES
        ),
    };
    let message = format!("{whole} holds no entry `{name}`; {held}");
    Refusal::new(Reason::NotFound, message)
}

/// The item `selector` names in the registered repository `repository`
/// names, which wins over the repository of the caller's space.
async fn in_repository(
    manager: &Manager,
    selector: Selector,
    repository: Option<shoal_protocol::repository::Selector>,
) -> Result<Selector> {
    let Some(repository) = repository else {
        return Ok(selector);
    };
    qualified(selector, registered_number(manager, repository).await?)
}

async fn registered_number(
    manager: &Manager,
    repository: shoal_protocol::repository::Selector,
) -> Result<RepositoryNumber> {
    let named = manager.repositories.repository(repository).await?;
    let registered = shoal_resolver::daemon::Repositories::registered(manager).await?;
    (registered.members.into_iter())
        .find(|registered| registered.repository.id == named.id)
        .map(|registered| registered.repository.number)
        .ok_or_else(|| anyhow::anyhow!("repository {} has no number here", named.id))
}

/// `path` with the entity or the set it starts from in the repository
/// `number`.
fn path_in(path: Path, number: RepositoryNumber) -> Result<Path> {
    let entities = match path.entities {
        Entities::Query(Query::One(selector)) => {
            Entities::Query(Query::One(qualified(selector, number)?))
        }
        Entities::Query(set @ Query::Set(_)) => {
            let reader = Reader {
                repository: Some(number),
                space: None,
            };
            let whole = set.whole_for(&reader);
            if whole == set {
                bail!(
                    "--repo names the repository of issues, PRs or CI runs that name none, not of {set}"
                );
            }
            Entities::Query(whole)
        }
        other @ (Entities::Current(_) | Entities::Acting) => other,
    };
    Ok(Path { entities, ..path })
}

/// `selector` with its issue, PR or CI run in the repository `number`.
fn qualified(selector: Selector, number: RepositoryNumber) -> Result<Selector> {
    let in_number = |item: RepositoryItem| match item.repository {
        Some(named) if named != number => bail!(
            "{selector} names {}, not the repository --repo names, {}",
            Selector::Repository(named),
            Selector::Repository(number)
        ),
        _ => Ok(RepositoryItem {
            repository: Some(number),
            ..item
        }),
    };
    Ok(match selector {
        Selector::Issue(item) => Selector::Issue(in_number(item)?),
        Selector::Pr(item) => Selector::Pr(in_number(item)?),
        Selector::Ci(item) => Selector::Ci(in_number(item)?),
        Selector::Post(PostItem {
            conversation: Conversation::Issue(issue),
            number: post,
        }) => Selector::Post(PostItem {
            conversation: Conversation::Issue(in_number(issue)?),
            number: post,
        }),
        Selector::Post(PostItem {
            conversation: Conversation::Pr(pr),
            number: post,
        }) => Selector::Post(PostItem {
            conversation: Conversation::Pr(in_number(pr)?),
            number: post,
        }),
        Selector::Review(ReviewItem {
            reviewed: Reviewed::Pr(pr),
            number: review,
        }) => Selector::Review(ReviewItem {
            reviewed: Reviewed::Pr(in_number(pr)?),
            number: review,
        }),
        Selector::Post(_)
        | Selector::Review(_)
        | Selector::Space(_)
        | Selector::Machine(_)
        | Selector::ThisMachine
        | Selector::Repository(_)
        | Selector::Alert(_)
        | Selector::Thread(_)
        | Selector::Approval(_) => {
            bail!(
                "--repo names the repository of an issue, PR or CI run, or what follows one, not of {selector}"
            )
        }
    })
}

/// Which part of a long section a read shows: at most `limit` entries or
/// files, those of a diff after the path `after`, and whether containers
/// come with their services.
#[derive(Default)]
pub(super) struct SectionPage {
    pub limit: Option<u32>,
    pub after: Option<String>,
    pub services: Services,
    /// The entry the read narrows to, so a section may skip reading others.
    pub entry: Option<String>,
}

async fn overview(
    manager: &Arc<Manager>,
    caller: &Caller,
    context: Option<&SpaceId>,
    selector: Selector,
) -> Result<Overview> {
    let (one, page) = ([Query::One(selector)], Page::default());
    let lines = shoal_resolver::status_lines(&**manager, caller, context, &one, &page);
    let mut lines = lines.await?;
    let Some(line) = lines.lines.pop() else {
        bail!("{selector} names nothing the caller reads");
    };
    let counted = shoal_resolver::relation_counts(&**manager, caller, context, selector);
    let (relations, partial) = counted.await?;
    lines.partial.extend(partial);
    lines.partial.sort();
    lines.partial.dedup();
    let reads = Reads::of(manager, caller, context, selector).await?;
    let (fields, summaries) = reads.summaries(selector.kind()).await;
    let (sections, unread) = SectionSummary::grouped(summaries);
    Ok(Overview {
        line,
        fields: fields.map(Box::new),
        relations,
        sections,
        unread,
        partial: lines.partial,
    })
}

/// The reads of one entity's sections, which a caller may see once the
/// entity resolves for it.
enum Reads<'a> {
    Space(SpaceReads<'a>),
    SpaceElsewhere(SpaceElsewhere<'a>),
    Machine(MachineReads<'a>),
    Forge(ForgeReads<'a>),
    Thread(ThreadReads<'a>),
    Alert {
        manager: &'a Manager,
        caller: &'a Caller,
        number: u64,
    },
    /// An entity of a kind that holds no sections, such as an approval
    /// request or a post.
    Bare(Selector),
}

impl<'a> Reads<'a> {
    async fn of(
        manager: &'a Arc<Manager>,
        caller: &'a Caller,
        context: Option<&SpaceId>,
        selector: Selector,
    ) -> Result<Self> {
        let resolved = shoal_resolver::resolve(&**manager, caller, context, selector).await?;
        Ok(match resolved.entity {
            Entity::Space { id, .. } => match manager.spaces.find_space(&id).await? {
                Some(_) => Self::Space(SpaceReads::new(manager, caller, &id)),
                None => Self::SpaceElsewhere(
                    SpaceElsewhere::locate(manager, caller, id, resolved.selector).await,
                ),
            },
            Entity::Machine { id, .. } => Self::Machine(MachineReads::new(manager, caller, id)),
            Entity::Repository { id, .. } => {
                Self::Forge(ForgeReads::repository(manager, caller, id))
            }
            Entity::Item { url } => Self::Forge(ForgeReads::item(manager, caller, url).await?),
            Entity::Thread { number } => Self::Thread(ThreadReads::new(manager, caller, number)),
            Entity::Alert { number } => Self::Alert {
                manager,
                caller,
                number,
            },
            Entity::Approval { .. }
            | Entity::ThreadPost { .. }
            | Entity::ItemPost { .. }
            | Entity::Review { .. }
            | Entity::PrReview { .. } => Self::Bare(resolved.selector),
        })
    }

    async fn section(&self, section: Section, page: &SectionPage) -> Result<Content> {
        match self {
            Self::Space(reads) => reads.section(section, page).await,
            Self::SpaceElsewhere(reads) => reads.section(section, page).await,
            Self::Machine(reads) => reads.section(section, page).await,
            Self::Forge(reads) => reads.section(section, page).await,
            Self::Thread(reads) => reads.section(section).await,
            Self::Alert {
                manager,
                caller,
                number,
            } if section == Section::Files => alert_files(manager, caller, *number).await,
            Self::Alert { number, .. } => bail!("{} holds no {section}", Selector::Alert(*number)),
            Self::Bare(selector) => bail!("{selector} holds no sections"),
        }
    }

    /// A space's own fields, where the space's status reads, and what an
    /// overview says of each section of an entity of `kind` with content,
    /// in the order its kind lists them; one that cannot be read says why.
    async fn summaries(&self, kind: Kind) -> (Option<SpaceFields>, Vec<SectionSummary>) {
        match self {
            Self::Space(reads) => reads.every_section().await,
            Self::SpaceElsewhere(reads) => reads.every_section().await,
            Self::Machine(_)
            | Self::Forge(_)
            | Self::Thread(_)
            | Self::Alert { .. }
            | Self::Bare(_) => {
                let mut summaries = Vec::new();
                for section in Section::of(kind) {
                    let page = SectionPage::default();
                    let content = self.section(*section, &page).await;
                    summaries.extend(summarized((*section, content)));
                }
                (None, summaries)
            }
        }
    }
}

/// What an overview says of a section read as `content`; none for one
/// that holds nothing.
fn summarized((section, content): (Section, Result<Content>)) -> Option<SectionSummary> {
    let summary = match content {
        Ok(content) => content.summary()?,
        Err(error) => unread_summary(&error),
    };
    Some(SectionSummary { section, summary })
}

/// Each of `sections`, which `error` kept unread.
fn unread(sections: &[Section], error: &anyhow::Error) -> Vec<SectionSummary> {
    let summary = unread_summary(error);
    (sections.iter())
        .map(|section| SectionSummary {
            section: *section,
            summary: summary.clone(),
        })
        .collect()
}

/// A section that `error` kept unread, with the code its caller would get
/// for the same read alone, or the other machine's that refused it.
fn unread_summary(error: &anyhow::Error) -> Summary {
    let remote = (error.chain()).find_map(|cause| cause.downcast_ref::<RemoteError>());
    let code = match (remote, super::super::answer::failure(error)) {
        (Some(remote), _) => remote.code.clone(),
        (None, Body::Error { code, .. }) => code,
        (None, Body::OutsideReach(_)) => ErrorCode::ScopeDenied,
        (None, _) => ErrorCode::OperationFailed,
    };
    Summary::Unread {
        code,
        error: format!("{error:#}"),
    }
}

/// The request `method` once the caller's scope confines it, as it does
/// the same request read alone, so a section shows no more than that
/// request would.
pub(super) async fn confined(
    manager: &Manager,
    caller: &Caller,
    method: impl Into<Operation>,
) -> Result<Operation> {
    let mut operation = method.into();
    super::super::scope::confine(manager, caller.clone(), &mut operation).await?;
    Ok(operation)
}

/// The machine's global config file and the files in the directories
/// `layers` names.
pub(super) fn config_files(
    manager: &Manager,
    layers: shoal_protocol::config::check::ConfigFiles,
) -> Content {
    use shoal_core::config::repo::{local_config_path, worktree_config_path};
    Content::Config {
        global: shoal_core::config::Config::path(&manager.paths),
        repository: layers.repository.as_deref().map(local_config_path),
        worktree: layers.worktree.as_deref().map(worktree_config_path),
    }
}

async fn alert_files(manager: &Manager, caller: &Caller, number: u64) -> Result<Content> {
    let alerts = shoal_resolver::daemon::Alerts::held(manager, caller).await?;
    let found = alerts
        .into_iter()
        .find(|alert| alert.id.unsigned_abs() == number);
    match found {
        Some(alert) => Ok(Content::AlertFiles { files: alert.files }),
        None => bail!("{} is gone", Selector::Alert(number)),
    }
}

impl Checked for OverviewMethod {
    /// The resolver checks that the caller reads the entity, and a read of
    /// a space's sections that it reads the space's status.
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ViewRows { .. }
            | Self::ViewOverview { .. }
            | Self::ViewSection { .. }
            | Self::ViewLabels { .. }
            | Self::ReadSpaceSections { .. }
            | Self::ReadSpaceSection { .. }
            | Self::ReadMachineLeases { .. }
            | Self::AwaitCommit { .. } => None,
        }
    }
}

impl Scoped for OverviewMethod {
    async fn scope(&mut self, _: &Manager, _: &Caller) -> Result<Option<&mut SpaceSelector>> {
        Ok(None)
    }

    fn need(&self) -> Need {
        Need::Read(Reading::Only)
    }
}

#[cfg(test)]
mod tests;
