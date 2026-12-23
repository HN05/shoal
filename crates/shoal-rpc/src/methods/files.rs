//! Files attached to a space, which this machine reads, fetches and writes
//! where the client runs.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, files};
use shoal_core::fetched_copies::Fetching;
use shoal_protocol::{
    files::{AttachedFile, KeptCopy, NewFile},
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

pub mod copies;

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The files attached to the space `space` names, else to the client's
/// own; with `local_copies`, each with this machine's copy, fetched from
/// the machine that keeps it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub local_copies: bool,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/files/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::files::list");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<AttachedFile>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<AttachedFile>> {
        let space = current::own_space(context, self.space).await?;
        let listed = files::list(space).send(&context.daemon).await?;
        if !self.local_copies {
            return Ok(listed);
        }
        let mut kept_here = Vec::with_capacity(listed.len());
        for mut file in listed {
            let path = local_copy(&context.daemon, &file).await?;
            file.copy = KeptCopy::Here { path };
            kept_here.push(file);
        }
        Ok(kept_here)
    }
}

/// This machine's copy of `file`: Shoal's own, or else one fetched from
/// the machine that keeps it.
async fn local_copy(daemon: &impl Daemon, file: &AttachedFile) -> anyhow::Result<PathBuf> {
    if let Some(path) = file.path() {
        return Ok(path.to_path_buf());
    }
    let space = SpaceSelector::id(&file.space.id);
    let directory = files::fetched_directory(daemon, space.clone()).await?;
    let read = files::read(daemon, space, file.id).await?;
    let mut fetching = Fetching::create(&directory, file)?;
    read.write_to(&mut fetching).await?;
    fetching.finish()
}

/// Attach `files`, by path, to the space `space` names, else to the
/// client's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub files: Vec<NewFile>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Add {
    const NAME: &'static str = "shoal/files/add";
    const CLIENT: Option<&'static str> = Some("shoal_client::files::add");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<AttachedFile>;
}

impl Method for Add {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<AttachedFile>> {
        let attached = crate::files::attached(context, self.files)?;
        let space = current::own_space(context, self.space).await?;
        files::add(space, attached).send(&context.daemon).await
    }
}

/// Delete the files attached to the space `space` names, else to the
/// client's own: those `names` and record `ids` select, else all of them.
/// With `every`, it deletes the files of every workspace without a running
/// agent or command and of every removed space.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Remove {
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub ids: Vec<i64>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub every: bool,
}

impl Declaration for Remove {
    const NAME: &'static str = "shoal/files/remove";
    const CLIENT: Option<&'static str> = Some("shoal_client::files::remove");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<AttachedFile>;
}

impl Method for Remove {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<AttachedFile>> {
        let space = match self.every {
            true if self.space.is_some() || !(self.names.is_empty() && self.ids.is_empty()) => {
                let message = "`every` deletes the files of every space; name no space or file";
                return Err(current::invalid(message.to_owned()));
            }
            true => None,
            false => Some(current::own_space(context, self.space).await?),
        };
        (files::remove(space, self.names, self.ids))
            .send(&context.daemon)
            .await
    }
}
