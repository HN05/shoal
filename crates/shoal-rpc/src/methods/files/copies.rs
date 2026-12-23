//! Copies of a space's attached files: into another space, or into a
//! directory where the client runs.
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, files};
use shoal_core::file_copies::{self, Copying};
use shoal_protocol::{files::AttachedFile, protocol::ErrorCode, space_names::SpaceSelector};

use super::ERRORS;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Attach to the space `space` names, else to the client's own, copies of
/// the files of the space `from` names that `names` and record `ids`
/// select, else of all of them.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddFrom {
    pub from: SpaceSelector,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub ids: Vec<i64>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for AddFrom {
    const NAME: &'static str = "shoal/files/add_from";
    const CLIENT: Option<&'static str> = Some("shoal_client::files::add_from");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("from");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<AttachedFile>;
}

impl Method for AddFrom {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<AttachedFile>> {
        let from = current::space(context, self.from).await?;
        let to = current::own_space(context, self.space).await?;
        (files::add_from(from, to, self.names, self.ids))
            .send(&context.daemon)
            .await
    }
}

/// Copy the files of the space `space` names that `names` and record `ids`
/// select, else all of them, into `directory`, by default the client's
/// working directory; the paths it wrote. It writes none unless it may
/// write them all, and replaces an existing file only with `overwrite`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Copy {
    pub space: SpaceSelector,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub ids: Vec<i64>,
    #[serde(default)]
    pub directory: Option<PathBuf>,
    #[serde(default)]
    pub overwrite: bool,
}

impl Declaration for Copy {
    const NAME: &'static str = "shoal/files/copy";
    const CLIENT: Option<&'static str> = Some("shoal_client::files::read");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<PathBuf>;
}

impl Method for Copy {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<PathBuf>> {
        let directory = destination(context.directory(), self.directory)?;
        let space = current::space(context, self.space).await?;
        let daemon = &context.daemon;
        let selected = files::selected(daemon, space, &self.names, &self.ids).await?;
        let copies =
            file_copies::destinations(&selected, &directory, self.overwrite, "`overwrite`")?;
        let mut written = Vec::with_capacity(copies.len());
        for (file, path) in copies {
            let mut copying = Copying::create(&path, self.overwrite)?;
            let space = SpaceSelector::id(&file.space.id);
            files::read(daemon, space, file.id)
                .await?
                .write_to(&mut copying)
                .await?;
            written.push(copying.finish()?);
        }
        Ok(written)
    }
}

/// `directory`, a relative one taken from the client's `working`
/// directory, else that directory.
fn destination(working: Option<&Path>, directory: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    match (directory, working) {
        (Some(directory), Some(working)) => Ok(working.join(directory)),
        (Some(directory), None) if directory.is_absolute() => Ok(directory),
        (None, Some(working)) => Ok(working.to_path_buf()),
        _ => Err(current::invalid(
            "the client has no working directory; name an absolute `directory`".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests;
