use anyhow::Result;

use super::Bitbucket;
use crate::{
    capability,
    conventions::labels::{change::LabelWrites, history::LabelHistory, uses::LabelCounts},
    transport::account::Account,
};
use shoal_forge_types::{ForgeRepo, capability::Capability, conventions::labels::uses::LabelUses};

impl LabelHistory for Bitbucket {}

impl LabelWrites for Bitbucket {}

impl LabelCounts for Bitbucket {
    async fn label_uses(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _name: &str,
    ) -> Result<LabelUses> {
        Err(capability::unsupported(self, Capability::Labels))
    }
}
