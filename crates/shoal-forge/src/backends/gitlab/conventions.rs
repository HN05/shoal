use serde_json::Value;

use super::GitLab;
use crate::{
    conventions::{Conventions, Lookup, Templates},
    transport::api::TransportRequests,
};
use shoal_forge_types::{ForgeRepo, conventions::labels::LabelSource, items::link::ItemKind};

impl Conventions for GitLab {
    /// GitLab's scoped labels are named `key::value`.
    fn exclusive_label(&self, name: &str, _label: &Value) -> bool {
        name.contains("::")
    }

    /// A project's label list includes its ancestor groups' labels.
    fn label_source(&self, label: &Value) -> LabelSource {
        match label["is_project_label"].as_bool() {
            Some(false) => LabelSource::Inherited,
            _ => LabelSource::Repository,
        }
    }

    /// The project's milestones and those of the groups above it, which lists
    /// both open and closed ones unless asked for one state.
    fn milestones_endpoint(&self, repo: &ForgeRepo) -> String {
        repo.repo_endpoint("milestones?include_ancestors=true")
    }
}

impl Templates for GitLab {
    fn template_lookups(&self, kind: ItemKind) -> Vec<(&'static str, Lookup)> {
        match kind {
            ItemKind::Pr => vec![(
                ".gitlab/merge_request_templates",
                Lookup::File("default.md"),
            )],
            ItemKind::Issue => vec![(".gitlab", Lookup::Directory("issue_templates"))],
        }
    }
}
