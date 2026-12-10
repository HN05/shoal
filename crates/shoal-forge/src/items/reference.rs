use anyhow::Result;

use crate::{ItemRef, RepoRequests, hosts::HostTypes};
use shoal_forge_types::ForgeRepo;

#[shoal_forge_derive::extension(pub ReferenceRequests)]
impl ItemRef {
    pub async fn forge(&self, hosts: &impl HostTypes) -> Result<ForgeRepo> {
        ForgeRepo::resolve(&self.repository().repository_url(), hosts).await
    }
}
