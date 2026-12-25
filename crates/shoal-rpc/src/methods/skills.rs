//! The skills Shoal installs from its skill sources into the AI tools'
//! skill directories. A change asks first which source to change where
//! several could take it, and whether to replace a skill the source holds.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, skills};
use shoal_protocol::{
    protocol::ErrorCode,
    skills::{Replacing, SkillChange, SkillChangeOutcome, SkillEdit, SkillListing},
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    files,
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::ScopeDenied];

/// The skill sources and the skills in the AI tools' skill directories, of
/// this machine, which `m.` also names, or of the joined machine `machine`
/// names by its number, name or ID.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub machine: Option<String>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/skills/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::skills::list");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SkillListing;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SkillListing> {
        skills::list(&context.daemon, current::machine(self.machine)).await
    }
}

/// Add the skill at `path`, a Markdown file that becomes its `SKILL.md` or
/// a folder that holds one, to the skill source `source`, which installs it
/// on every machine. `name` and `description` fill in what its frontmatter
/// lacks. Where the source holds a skill of its name, the outcome asks to
/// confirm the diff first; pass its `accept` back to replace that skill.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub path: PathBuf,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub accept: Option<String>,
}

impl Declaration for Add {
    const NAME: &'static str = "shoal/skills/add";
    const CLIENT: Option<&'static str> = Some("shoal_client::skills::change");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("path");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SkillChangeOutcome;
}

impl Method for Add {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SkillChangeOutcome> {
        let change = SkillChange {
            source: self.source,
            replace: self
                .accept
                .map_or(Replacing::Ask, |diff| Replacing::Accepted { diff }),
            edit: SkillEdit::Add {
                path: files::local(context.directory(), self.path)?,
                name: self.name,
                description: self.description,
            },
        };
        skills::change(&context.daemon, change).await
    }
}

/// Remove the skill `name` from the skill source `source`, and so from
/// every machine.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Remove {
    pub name: String,
    #[serde(default)]
    pub source: Option<String>,
}

impl Declaration for Remove {
    const NAME: &'static str = "shoal/skills/remove";
    const CLIENT: Option<&'static str> = Some("shoal_client::skills::change");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SkillChangeOutcome;
}

impl Method for Remove {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SkillChangeOutcome> {
        let change = SkillChange {
            source: self.source,
            replace: Replacing::Ask,
            edit: SkillEdit::Remove { name: self.name },
        };
        skills::change(&context.daemon, change).await
    }
}
