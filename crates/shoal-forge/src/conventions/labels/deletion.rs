use anyhow::Result;

use super::{LabelRequests, LabelSteps, change::LabelWrites, uses::LabelCounts};
use crate::transport::{
    account::Account,
    api::{Request, TransportRequests},
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{LabelRefusal, LabelSource, check_unchanged, deletion::DeletionPlan},
    raw::HttpMethod,
};

#[shoal_forge_derive::extension(pub LabelDeletionRequests)]
impl ForgeRepo {
    /// Reads what deleting the repository's label `name` would remove,
    /// changing nothing.
    pub async fn plan_label_deletion(&self, account: &Account, name: &str) -> Result<DeletionPlan> {
        let label = self.label_target(account, name).await?;
        let uses = (self.kind().label_uses(self, account, &label.label.name)).await?;
        Ok(DeletionPlan { label, uses })
    }

    /// Deletes the planned label as long as it is the repository's own and
    /// it and the open issues and PRs that carry it are as the plan read
    /// them.
    pub async fn delete_label(&self, account: &Account, plan: DeletionPlan) -> Result<()> {
        let name = &plan.label.label.name;
        if plan.label.label.source != LabelSource::Repository {
            return Err(LabelRefusal::Inherited { name: name.clone() }.into());
        }
        let labels = self.identified_labels(account).await?;
        if check_unchanged(&labels, &plan.label).is_err() {
            return Err(LabelRefusal::PlanOutdated { name: name.clone() }.into());
        }
        let uses = self.kind().label_uses(self, account, name).await?;
        if uses != plan.uses {
            return Err(LabelRefusal::UsesChanged {
                name: name.clone(),
                planned: plan.uses,
                current: uses,
            }
            .into());
        }
        let endpoint = self.repo_endpoint(&self.kind().label_path(&plan.label));
        let deleted = (self.send(account, &Request::new(HttpMethod::Delete, endpoint, None))).await;
        self.forget_labels(account);
        deleted.map(drop)
    }
}

#[cfg(test)]
mod tests;
