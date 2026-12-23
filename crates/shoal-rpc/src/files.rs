//! Files a client names by path, which `shoal rpc` reads where the client
//! runs.
use std::path::{Path, PathBuf};

use shoal_protocol::{
    files::NewFile,
    forge::items::attach::{self, Attachment, references},
};

use crate::{current, session::Context};

/// `path` where the client runs: a relative one taken from the client's
/// `working` directory, which it requires.
pub(crate) fn local(working: Option<&Path>, path: PathBuf) -> anyhow::Result<PathBuf> {
    match working {
        Some(working) => Ok(working.join(path)),
        None if path.is_absolute() => Ok(path),
        None => Err(current::invalid(format!(
            "the client has no working directory; name {} by its absolute path",
            path.display()
        ))),
    }
}

/// `files` by absolute path, a relative one taken from the client's
/// working directory, each checked as one Shoal attaches.
pub(crate) fn attached<D>(
    context: &Context<D>,
    files: Vec<NewFile>,
) -> anyhow::Result<Vec<NewFile>> {
    let attached = (files.into_iter())
        .map(|file| {
            let path = match (file.path.is_absolute(), context.directory()) {
                (false, Some(directory)) => directory.join(&file.path),
                _ => file.path,
            };
            shoal_protocol::files::check_path(&path)?;
            let file = NewFile { path, ..file };
            file.check()?;
            Ok(file)
        })
        .collect::<anyhow::Result<Vec<NewFile>>>()?;
    shoal_protocol::files::check_sent(&attached)?;
    Ok(attached)
}

/// `body` and the `attachments` it carries, each path taken from the
/// client's working `directory`, where the body's image references to them
/// resolve too.
pub(crate) fn content(
    directory: Option<&Path>,
    body: Option<String>,
    attachments: Vec<Attachment>,
) -> anyhow::Result<(Option<String>, Vec<Attachment>)> {
    let Some(directory) = directory else {
        attach::check_all(&attachments)?;
        return Ok((body, attachments));
    };
    let attachments: Vec<Attachment> = (attachments.into_iter())
        .map(|attachment| Attachment {
            path: directory.join(&attachment.path),
            ..attachment
        })
        .collect();
    attach::check_all(&attachments)?;
    let body = body.map(|text| references::resolve_references(&text, &attachments, &[directory]));
    Ok((body, attachments))
}

#[cfg(test)]
mod tests;
