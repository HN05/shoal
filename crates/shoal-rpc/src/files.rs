//! Files a client names by path, which `shoal rpc` reads where the client
//! runs.
use shoal_protocol::files::NewFile;

use crate::session::Context;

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
