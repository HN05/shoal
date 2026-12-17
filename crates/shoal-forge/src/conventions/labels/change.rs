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
        check_free, check_unchanged,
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
            let derived = self.kind().exclusive_label(name, &Value::Null);
            if requested != derived {
                return Err(capability::unsupported(
                    &self.kind(),
                    Capability::ExclusiveLabels,
                ));
            }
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
