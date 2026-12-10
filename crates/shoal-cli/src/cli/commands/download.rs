use std::{io::Write as _, path::Path};

use anyhow::{Context as _, Result};

use crate::client::output::download::Written;
use crate::{
    cli::{
        args::repository::DownloadArgs,
        client,
        commands::items::select_repo_context,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
    },
    forge::download::Download,
};

/// `--output -` passes the file's bytes through instead.
impl LeafCommand for DownloadArgs {
    const PATH: &'static [&'static str] = &["forge", "download"];
    const EFFECT: Effect = Effect::Read;
    type Output = Written;
}

pub(super) async fn download(
    ctx: &CommandContext<DownloadArgs>,
    args: DownloadArgs,
) -> Result<i32> {
    // Refuse a bad URL before the picker asks for anything.
    shoal_forge::download::check_url(&args.url)?;
    let target = select_repo_context(ctx, args.repo).await?;
    let download = ctx
        .progress(
            "Downloading",
            client::forge_download(&ctx.paths, target, args.url),
        )
        .await?;
    if args.output == Path::new("-") {
        write_stdout(&download.bytes)?;
        return Ok(0);
    }
    let written = save(&args.output, download)?;
    ctx.show(written, |written| {
        outln!("Saved {} ({} bytes)", written.path.display(), written.bytes);
    })?;
    Ok(0)
}

fn write_stdout(bytes: &[u8]) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(bytes)
        .and_then(|()| stdout.flush())
        .context("write the file to standard output")
}

fn save(output: &Path, download: Download) -> Result<Written> {
    let path =
        std::path::absolute(output).with_context(|| format!("resolve {}", output.display()))?;
    std::fs::write(&path, &download.bytes).with_context(|| format!("write {}", path.display()))?;
    Ok(Written {
        path,
        bytes: download.bytes.len(),
        content_type: download.content_type,
    })
}
