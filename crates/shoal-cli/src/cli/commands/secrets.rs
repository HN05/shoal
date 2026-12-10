//! `shoal acquire secret`. The value is fetched only where the secret is used.
use crate::cli::args::resources::AcquireSecretArgs;
use crate::cli::context::CommandContext;
use crate::cli::leaf::{Effect, LeafCommand};
use crate::client::output::leases::SecretAcquired;
use anyhow::Result;

use super::acquisition::{Finish, obtain};
use crate::cli::{
    context::Context,
    output::{Palette, Style},
};
use crate::client::leases;
use shoal_protocol::secrets::{SecretApproval, SecretCatalog, SecretGrant, SecretRequest};
use shoal_protocol::space_names::SpaceSelector;

/// Exit 2 means a pending or denied approval. A queued request returns only
/// once approved or denied.
impl LeafCommand for AcquireSecretArgs {
    const PATH: &'static [&'static str] = &["acquire", "secret"];
    const EFFECT: Effect = Effect::Action;
    type Output = SecretAcquired;
}

pub(super) async fn acquire(
    ctx: &CommandContext<AcquireSecretArgs>,
    workspace: SpaceSelector,
    name: String,
    reason: Option<String>,
    queue: bool,
) -> Result<i32> {
    let outcome = obtain(ctx, &format!("secret {name}"), queue, async || {
        let request = SecretRequest {
            reason: reason.clone(),
            source: None,
        };
        let acquiring = leases::acquire_secret(workspace.clone(), name.clone(), request);
        acquiring.send(&ctx.paths).await
    })
    .await?;
    outcome.finish(
        ctx,
        |grant| ctx.emit(&describe(&grant), grant),
        std::convert::identity,
    )
}

pub(super) async fn fetch_catalog(
    ctx: &Context,
    workspace: &SpaceSelector,
) -> Result<SecretCatalog> {
    leases::secret_catalog(&ctx.paths, workspace.clone()).await
}

pub(super) fn render_catalog(catalog: &SecretCatalog, palette: Palette) {
    for secret in &catalog.secrets {
        let delivery = if secret.tools.is_empty() {
            "agent environment".to_owned()
        } else {
            format!("tools: {}", secret.tools.join(", "))
        };
        outln!(
            "{}: {delivery}{}",
            palette.paint(Style::Heading, &secret.name),
            if secret.requires_approval {
                format!("; approval required ({})", secret.approval_lifetime)
            } else {
                String::new()
            }
        );
    }
    if catalog.secrets.is_empty() {
        outln!("No configured secrets");
    }
}

fn describe(grant: &SecretGrant) -> String {
    match grant.approval {
        SecretApproval::Approved => format!("Secret {}: access approved", grant.name),
        SecretApproval::NotNeededForCaller => {
            format!("Secret {}: no approval required", grant.name)
        }
    }
}
