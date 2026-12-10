use anyhow::Result;

use crate::transport::account::Account;
use shoal_forge_types::{
    ForgeRepo,
    backends::{ForgeKind, Routes},
    capability::{Capabilities, Capability, Support, Supports, Unsupported},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait ServerSupport: Supports {
    async fn server_support(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        capability: Capability,
    ) -> Result<Support> {
        Ok(self.support(capability))
    }
}

pub(crate) fn require(backend: &(impl Supports + ?Sized), capability: Capability) -> Result<()> {
    match backend.support(capability) {
        Support::Supported => Ok(()),
        Support::Unsupported(_) => Err(unsupported(backend, capability)),
    }
}

pub(crate) fn unsupported(
    backend: &(impl Supports + ?Sized),
    capability: Capability,
) -> anyhow::Error {
    let hint = match backend.support(capability) {
        Support::Unsupported(hint) => hint,
        Support::Supported => None,
    };
    Unsupported {
        forge: backend.name(),
        capability,
        hint,
    }
    .into()
}

#[shoal_forge_derive::extension(pub CapabilityRequests)]
impl ForgeRepo {
    pub fn require(&self, capability: Capability) -> Result<()> {
        require(&self.kind(), capability)
    }

    pub fn require_all(&self, capabilities: impl IntoIterator<Item = Capability>) -> Result<()> {
        capabilities
            .into_iter()
            .try_for_each(|capability| self.require(capability))
    }

    pub async fn require_on_server(&self, account: &Account, capability: Capability) -> Result<()> {
        match self
            .kind()
            .server_support(self, account, capability)
            .await?
        {
            Support::Supported => Ok(()),
            Support::Unsupported(hint) => Err(Unsupported {
                forge: self.kind().name(),
                capability,
                hint,
            }
            .into()),
        }
    }

    pub async fn server_capabilities(&self, account: &Account) -> Result<Capabilities> {
        let mut supports = Vec::new();
        for &capability in Capability::ALL {
            let support = self
                .kind()
                .server_support(self, account, capability)
                .await?;
            supports.push((capability, support));
        }
        Ok(Capabilities::listed(&self.kind(), supports))
    }
}

#[cfg(test)]
mod tests;
