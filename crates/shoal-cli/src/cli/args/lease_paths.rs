//! What `acquire` and `release` act on: a path such as `s12/ports/web`,
//! read with the options that fit its kind.
use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::threads::ThreadNumber;
use shoal_selectors::{Entities, LeaseKind, LeaseNaming, Member, Path, Section, Selector};

use super::space_arg::SpaceArg;

pub mod old_words;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseArg {
    /// A thread, which a hold keeps.
    Thread(ThreadNumber),
    Leases(LeasePath),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeasePath {
    /// None for the space the command acts in.
    pub space: Option<SpaceArg>,
    pub named: Named,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    Every,
    Kind(LeaseKind),
    /// One lease as a path spells it after its kind, or a pool alone.
    Lease {
        kind: LeaseKind,
        name: String,
    },
}

/// A lease to acquire, with the name to ask for. None where a picker or an
/// error asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Port {
        name: Option<String>,
    },
    Sim {
        name: String,
    },
    Containers,
    Resource {
        pool: Option<String>,
        name: String,
    },
    Repo {
        resource: Option<String>,
        name: String,
    },
    Secret {
        name: String,
    },
}

/// The name of a simulator lease or a permit that names none.
const DEFAULT_NAME: &str = "default";

/// An option of `acquire` that only some kinds take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcquireOption {
    Name,
    Member,
    Mode,
    Port,
    Env,
    OnConflict,
    Profile,
    Device,
    Runtime,
    Clean,
    Queue,
}

impl LeaseArg {
    pub fn parse(text: &str) -> Result<Self> {
        if matches!(Selector::parse(text), Ok(Selector::Thread(_))) {
            return Ok(Self::Thread(text.parse()?));
        }
        let mut paths = Path::parse_all(text)?;
        let path = paths.pop().context("name a lease, such as ports/web")?;
        ensure!(
            paths.is_empty(),
            "`{text}` names several paths; give one, such as ports/web"
        );
        let space = match &path.entities {
            Entities::Acting => None,
            entities => Some(SpaceArg::parse(&entities.to_string())?),
        };
        let named = match path.member {
            Some(Member::Section(Section::Leases)) => Named::Every,
            Some(Member::Section(section)) => match LeaseKind::of(section) {
                Some(kind) => Named::Kind(kind),
                None => bail!("`{text}` names no lease; {}", forms()),
            },
            Some(Member::Lease { kind, name }) => Named::Lease { kind, name },
            Some(Member::LeaseValue { kind, name, .. }) => {
                bail!("`{text}` names a value of a lease; name the lease {kind}/{name}")
            }
            Some(Member::Property(_) | Member::Entry { .. }) | None => {
                bail!("`{text}` names no lease; {}", forms())
            }
        };
        Ok(Self::Leases(LeasePath { space, named }))
    }

    /// The pool it names a lease in.
    pub fn pool(&self) -> Option<&str> {
        match self {
            Self::Leases(LeasePath {
                named: Named::Lease { kind, name },
                ..
            }) if kind.naming() == LeaseNaming::PoolAndName => name.split('/').next(),
            Self::Thread(_) | Self::Leases(_) => None,
        }
    }
}

impl std::str::FromStr for LeaseArg {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::parse(text)
    }
}

impl clap::builder::ValueParserFactory for LeaseArg {
    type Parser = fn(&str) -> Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

impl LeasePath {
    /// The space it names, else the one `given` beside it, which it refuses
    /// where the path names one too.
    pub fn space_or(&self, given: Option<SpaceArg>) -> Result<Option<SpaceArg>> {
        match (&self.space, given) {
            (Some(named), Some(given)) => {
                bail!("the path names the space {named}; drop --space {given}")
            }
            (named, given) => Ok(named.clone().or(given)),
        }
    }
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Every => Section::Leases.fmt(f),
            Self::Kind(kind) => kind.fmt(f),
            Self::Lease { kind, name } => write!(f, "{kind}/{name}"),
        }
    }
}

impl Named {
    pub fn kind(&self) -> Option<LeaseKind> {
        match self {
            Self::Every => None,
            Self::Kind(kind) | Self::Lease { kind, .. } => Some(*kind),
        }
    }

    /// Whether it names one lease, rather than a kind or a pool of them.
    pub fn is_one(&self) -> bool {
        match self {
            Self::Every => false,
            Self::Kind(kind) => kind.naming().words() == 0,
            Self::Lease { kind, name } => name.split('/').count() == kind.naming().words(),
        }
    }

    /// It with the lease `name` of the pool it names, as `--name` gives it.
    pub fn with_name(self, name: Option<&str>) -> Result<Self> {
        let Some(given) = name else {
            return Ok(self);
        };
        match self {
            Self::Lease { kind, name }
                if kind.naming() == LeaseNaming::PoolAndName && !name.contains('/') =>
            {
                Ok(Self::Lease {
                    kind,
                    name: format!("{name}/{given}"),
                })
            }
            Self::Lease { kind, name } => {
                bail!("{kind}/{name} already names its lease; drop --name {given}")
            }
            Self::Kind(kind) if kind.naming() == LeaseNaming::PoolAndName => {
                bail!("--name names a lease in a pool; name the pool, as in {kind}/POOL")
            }
            Self::Kind(kind) if kind.naming() == LeaseNaming::Name => {
                bail!("name the lease in its path, as {kind}/{given}")
            }
            Self::Kind(_) | Self::Every => bail!("--name names a lease in a pool"),
        }
    }

    /// Whether it names the lease `name` of `held`, where `name` is as a
    /// path spells it after its kind.
    pub fn names(&self, held: LeaseKind, name: Option<&str>) -> bool {
        match self {
            Self::Every => true,
            Self::Kind(kind) => *kind == held,
            Self::Lease { kind, name: wanted } => {
                let in_pool = |name: &str| {
                    kind.naming() == LeaseNaming::PoolAndName
                        && (name.split_once('/')).is_some_and(|(pool, _)| pool == wanted)
                };
                *kind == held && name.is_some_and(|name| name == wanted || in_pool(name))
            }
        }
    }

    /// The lease to acquire, refusing each option in `given` that its kind
    /// does not take.
    pub fn wanted(self, given: &[AcquireOption]) -> Result<Wanted> {
        let (kind, name) = match self {
            Self::Every => bail!("name one kind of lease; {}", forms()),
            Self::Kind(kind) => (kind, None),
            Self::Lease { kind, name } => (kind, Some(name)),
        };
        if let Some(option) = given.iter().find(|option| !option.fits(kind)) {
            bail!("{} does not fit {kind}", option.flag());
        }
        let or_default = |name: Option<String>| name.unwrap_or_else(|| DEFAULT_NAME.to_owned());
        let pooled = |path: Option<String>| match path {
            None => (None, DEFAULT_NAME.to_owned()),
            Some(path) => match path.split_once('/') {
                Some((pool, name)) => (Some(pool.to_owned()), name.to_owned()),
                None => (Some(path), DEFAULT_NAME.to_owned()),
            },
        };
        let required =
            |name: Option<String>| name.with_context(|| format!("name it, as in {kind}/NAME"));
        Ok(match kind {
            LeaseKind::Secrets => Wanted::Secret {
                name: required(name)?,
            },
            LeaseKind::Ports => Wanted::Port { name },
            LeaseKind::Sims => Wanted::Sim {
                name: or_default(name),
            },
            LeaseKind::Containers => Wanted::Containers,
            LeaseKind::Resources => {
                let (pool, name) = pooled(name);
                Wanted::Resource { pool, name }
            }
            LeaseKind::Repos => {
                let (resource, name) = pooled(name);
                Wanted::Repo { resource, name }
            }
        })
    }
}

impl AcquireOption {
    pub const fn flag(self) -> &'static str {
        match self {
            Self::Name => "--name",
            Self::Member => "--member",
            Self::Mode => "--mode",
            Self::Port => "--port",
            Self::Env => "--env",
            Self::OnConflict => "--on-conflict",
            Self::Profile => "--profile",
            Self::Device => "--device",
            Self::Runtime => "--runtime",
            Self::Clean => "--clean",
            Self::Queue => "--queue",
        }
    }

    const fn fits(self, kind: LeaseKind) -> bool {
        match self {
            Self::Name => matches!(kind, LeaseKind::Resources | LeaseKind::Repos),
            Self::Member | Self::Mode => matches!(kind, LeaseKind::Resources),
            Self::Port | Self::Env | Self::OnConflict => matches!(kind, LeaseKind::Ports),
            Self::Profile | Self::Device | Self::Runtime | Self::Clean => {
                matches!(kind, LeaseKind::Sims)
            }
            Self::Queue => matches!(
                kind,
                LeaseKind::Sims | LeaseKind::Resources | LeaseKind::Repos | LeaseKind::Secrets
            ),
        }
    }
}

fn forms() -> String {
    let kinds: Vec<String> = LeaseKind::ALL.iter().map(ToString::to_string).collect();
    format!(
        "a path is a kind ({}) and a name, such as ports/web or s12/ports/web",
        kinds.join(", ")
    )
}

#[cfg(test)]
mod tests;
