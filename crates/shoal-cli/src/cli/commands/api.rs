use std::{io::Read, path::Path};

use anyhow::{Context as _, Result};
use serde_json::Value;

use crate::client::output::forge::ApiResponse;
use crate::{
    cli::{
        args::repository::ApiArgs,
        client,
        commands::items::select_repo_context,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
    },
    forge::raw::{HttpMethod, RawRequest},
};

impl LeafCommand for ApiArgs {
    const PATH: &'static [&'static str] = &["forge", "api"];
    const EFFECT: Effect = Effect::Action;
    type Output = ApiResponse;
}

pub(super) async fn api(ctx: &CommandContext<ApiArgs>, args: ApiArgs) -> Result<i32> {
    let body = args.input.as_deref().map(read_json).transpose()?;
    // As with curl, a body makes the request a POST unless it names a method.
    let method = args.method.unwrap_or(match body {
        Some(_) => HttpMethod::Post,
        None => HttpMethod::Get,
    });
    let request = RawRequest {
        method,
        path: args.path,
        body,
    };
    // Refuse a bad path before the picker asks for anything.
    request.check()?;
    let target = select_repo_context(ctx, args.repo).await?;
    let response = ctx
        .progress("Requesting", client::forge_api(&ctx.paths, target, request))
        .await?;
    ctx.show(ApiResponse(response), |ApiResponse(response)| {
        outln!("{response:#}");
    })?;
    Ok(0)
}

fn read_json(path: &Path) -> Result<Value> {
    let text = if path == Path::new("-") {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("read the request body from standard input")?;
        text
    } else {
        std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?
    };
    serde_json::from_str(&text).context("the request body is not JSON")
}
