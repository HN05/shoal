use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value};

use super::{LabelSteps, Listed};
use crate::{
    capability::{self, CapabilityRequests},
    conventions::Conventions,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::Capability,
    conventions::labels::{
        Identified, Label, LabelSource,
        change::{LabelColor, LabelEdit, NewLabel},
        check_free, check_unchanged, target,
    },
    raw::HttpMethod,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait LabelWrites {
    fn label_color(&self, color: &LabelColor) -> String {
        color.hash_prefixed()
    }

    fn label_path(&self, label: &Identified) -> String {
        format!("labels/{}", label.id)
    }

    fn label_edit_method(&self) -> HttpMethod {
        HttpMethod::Patch
    }

    fn renamed_label_field(&self) -> &'static str {
        "new_name"
    }
}

#[shoal_forge_derive::extension(pub LabelChangeRequests, pub(crate) LabelChangeSteps)]
impl ForgeRepo {
    pub async fn create_label(&self, account: &Account, new: &NewLabel) -> Result<Identified> {
        new.check()?;
        let labels = self.identified_labels(account).await?;
        let kind = self.kind();
        check_free(&labels, &new.name, kind.label_names_fold_case(), None)?;
        let exclusive = (self.exclusive_field(account, new.exclusive, &new.name, false)).await?;
        let mut fields = Map::new();
        fields.insert("name".into(), new.name.clone().into());
        fields.insert("color".into(), kind.label_color(&new.color).into());
        fields.insert("description".into(), new.description.clone().into());
        if let Some(exclusive) = exclusive {
            fields.insert("exclusive".into(), exclusive.into());
        }
        let endpoint = self.repo_endpoint("labels");
        let request = Request::new(HttpMethod::Post, endpoint, Some(fields.into()));
        self.write_label(account, &request, exclusive).await
    }

    /// Edits `target` as long as the forge still lists it as it was read.
    pub async fn edit_label(
        &self,
        account: &Account,
        target: &Identified,
        edit: &LabelEdit,
    ) -> Result<Identified> {
        edit.check(&target.label.name)?;
        let labels = self.identified_labels(account).await?;
        check_unchanged(&labels, target)?;
        let kind = self.kind();
        let name = edit.name.as_deref().unwrap_or(&target.label.name);
        if name != target.label.name {
            check_free(&labels, name, kind.label_names_fold_case(), Some(target.id))?;
        }
        let exclusive =
            (self.exclusive_field(account, edit.exclusive, name, target.label.exclusive)).await?;
        let fields = edit_fields(kind, &target.label, edit, exclusive);
        if fields.is_empty() {
            return Ok(target.clone());
        }
        let endpoint = self.repo_endpoint(&kind.label_path(target));
        let request = Request::new(kind.label_edit_method(), endpoint, Some(fields.into()));
        self.write_label(account, &request, exclusive).await
    }

    /// The label creating `new` would make, refusing what creating it now
    /// would refuse. Changes nothing.
    pub async fn planned_label(&self, account: &Account, new: &NewLabel) -> Result<Label> {
        let label = self.created_label(new)?;
        let labels = self.identified_labels(account).await?;
        check_free(
            &labels,
            &new.name,
            self.kind().label_names_fold_case(),
            None,
        )?;
        (self.exclusive_field(account, new.exclusive, &new.name, false)).await?;
        Ok(label)
    }

    /// The repository's own label `name` names, and the label `edit` would
    /// make of it, refusing what editing it now would refuse. Changes
    /// nothing.
    pub async fn planned_edit(
        &self,
        account: &Account,
        name: &str,
        edit: &LabelEdit,
    ) -> Result<(Identified, Label)> {
        let labels = self.identified_labels(account).await?;
        let current = target(&labels, name, self.kind().label_names_fold_case())?;
        let edited = (self.checked_edit(account, &labels, &current, edit)).await?;
        Ok((current, edited))
    }

    /// The label `edit` would make of `current`, refusing what editing it
    /// now would refuse, including a change to `current` since it was read.
    /// Changes nothing.
    pub async fn planned_edit_of(
        &self,
        account: &Account,
        current: &Identified,
        edit: &LabelEdit,
    ) -> Result<Label> {
        let labels = self.identified_labels(account).await?;
        check_unchanged(&labels, current)?;
        (self.checked_edit(account, &labels, current, edit)).await
    }

    /// The repository's own label as creating `new` makes it, where the
    /// forge has one.
    pub async fn created_already(
        &self,
        account: &Account,
        new: &NewLabel,
    ) -> Result<Option<Label>> {
        let labels = self.identified_labels(account).await?;
        Ok((labels.into_iter())
            .map(|identified| identified.label)
            .find(|label| new.made(label)))
    }

    /// The label `current` names as `edit` leaves it, where the forge has
    /// it so.
    pub async fn edited_already(
        &self,
        account: &Account,
        current: &Identified,
        edit: &LabelEdit,
    ) -> Result<Option<Label>> {
        let labels = self.identified_labels(account).await?;
        Ok((labels.into_iter())
            .find(|listed| listed.id == current.id && edit.made(&current.label, &listed.label))
            .map(|listed| listed.label))
    }

    /// The label `new` makes, refusing what creating it would refuse
    /// before the forge reads its labels.
    fn created_label(&self, new: &NewLabel) -> Result<Label> {
        new.check()?;
        Ok(Label {
            name: new.name.clone(),
            description: new.description.clone(),
            color: new.color.hash_prefixed(),
            exclusive: self.resulting_exclusivity(new.exclusive, &new.name, false)?,
            source: LabelSource::Repository,
        })
    }

    /// The label `edit` makes of `current`, refusing what editing it would
    /// refuse among the repository's `labels`.
    async fn checked_edit(
        &self,
        account: &Account,
        labels: &[Identified],
        current: &Identified,
        edit: &LabelEdit,
    ) -> Result<Label> {
        let edited = self.edited_label(&current.label, edit)?;
        if edited.name != current.label.name {
            let fold_case = self.kind().label_names_fold_case();
            check_free(labels, &edited.name, fold_case, Some(current.id))?;
        }
        let current_exclusive = current.label.exclusive;
        (self.exclusive_field(account, edit.exclusive, &edited.name, current_exclusive)).await?;
        Ok(edited)
    }

    /// The label `edit` makes of `current`, refusing what editing it would
    /// refuse before the forge reads its labels.
    fn edited_label(&self, current: &Label, edit: &LabelEdit) -> Result<Label> {
        edit.check(&current.name)?;
        let name = edit.name.clone().unwrap_or_else(|| current.name.clone());
        let exclusive = self.resulting_exclusivity(edit.exclusive, &name, current.exclusive)?;
        Ok(Label {
            description: (edit.description.clone()).unwrap_or_else(|| current.description.clone()),
            color: (edit.color.as_ref())
                .map_or_else(|| current.color.clone(), LabelColor::hash_prefixed),
            name,
            exclusive,
            source: current.source,
        })
    }

    /// Whether a label named `name` is exclusive once `requested` applies
    /// to it, from `current`: a forge without the setting derives it from
    /// the name and refuses a request against that.
    fn resulting_exclusivity(
        &self,
        requested: Option<bool>,
        name: &str,
        current: bool,
    ) -> Result<bool> {
        if self.supports(Capability::ExclusiveLabels) {
            return Ok(requested.unwrap_or(current));
        }
        let derived = self.kind().exclusive_label(name, &Value::Null);
        match requested {
            Some(requested) if requested != derived => Err(capability::unsupported(
                &self.kind(),
                Capability::ExclusiveLabels,
            )),
            _ => Ok(derived),
        }
    }

    /// The exclusivity to send: none when the label already has the setting
    /// asked for, or when the forge derives it from the name as asked.
    async fn exclusive_field(
        &self,
        account: &Account,
        requested: Option<bool>,
        name: &str,
        current: bool,
    ) -> Result<Option<bool>> {
        let Some(requested) = requested else {
            return Ok(None);
        };
        if !self.supports(Capability::ExclusiveLabels) {
            self.resulting_exclusivity(Some(requested), name, current)?;
            return Ok(None);
        }
        if requested == current {
            return Ok(None);
        }
        (self.require_on_server(account, Capability::ExclusiveLabels)).await?;
        Ok(Some(requested))
    }

    async fn write_label(
        &self,
        account: &Account,
        request: &Request,
        exclusive: Option<bool>,
    ) -> Result<Identified> {
        let written = self.send(account, request).await;
        self.forget_labels(account);
        let listed = Listed {
            label: written?,
            source: LabelSource::Repository,
        };
        let label = (self.identified(&listed)).context("the forge's reply names no label")?;
        if let Some(exclusive) = exclusive {
            ensure!(
                label.label.exclusive == exclusive,
                "the forge changed label {} but left its exclusivity as it was",
                label.label.name
            );
        }
        Ok(label)
    }
}

fn edit_fields(
    kind: ForgeKind,
    current: &Label,
    edit: &LabelEdit,
    exclusive: Option<bool>,
) -> Map<String, Value> {
    let mut fields = Map::new();
    if let Some(name) = edit.name.as_ref().filter(|name| **name != current.name) {
        fields.insert(kind.renamed_label_field().into(), name.clone().into());
    }
    if let Some(color) = &edit.color {
        fields.insert("color".into(), kind.label_color(color).into());
    }
    if let Some(description) = &edit.description {
        fields.insert("description".into(), description.clone().into());
    }
    if let Some(exclusive) = exclusive {
        fields.insert("exclusive".into(), exclusive.into());
    }
    fields
}

#[cfg(test)]
mod tests;
