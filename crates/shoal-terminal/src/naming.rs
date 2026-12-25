use serde::{Deserialize, Serialize};

use crate::model::Repository;

const ISSUE_NUMBER: &str = "{issue_number}";
const ISSUE_TITLE: &str = "{issue_title}";

#[derive(Clone, Serialize, Deserialize)]
pub struct PlaceName {
    template: Option<String>,
    repo: String,
    issue_number: Option<u64>,
    issue_title: Option<String>,
}

impl PlaceName {
    pub fn new(template: Option<String>, repo: &Repository, issue: Option<(u64, &str)>) -> Self {
        Self {
            template,
            repo: repo.display_name().to_owned(),
            issue_number: issue.map(|(number, _)| number),
            issue_title: issue.map(|(_, title)| title.to_owned()),
        }
    }

    /// Whether `template` fills in the linked issue, which a caller has to
    /// look up.
    pub fn names_issue(template: &str) -> bool {
        [ISSUE_NUMBER, ISSUE_TITLE]
            .iter()
            .any(|field| template.contains(field))
    }

    pub fn templated(&self, template: Option<String>) -> Self {
        Self {
            template,
            ..self.clone()
        }
    }

    pub fn render(&self, branch: &str, name: &str) -> String {
        match &self.template {
            Some(template) => self.fill(template, branch, name),
            None => name.to_owned(),
        }
    }

    fn fill(&self, template: &str, branch: &str, name: &str) -> String {
        crate::placeholders::render(
            template,
            &[
                ("{repo}", &self.repo),
                ("{branch}", branch),
                ("{name}", name),
                (
                    ISSUE_NUMBER,
                    &self.issue_number.map(|n| n.to_string()).unwrap_or_default(),
                ),
                (ISSUE_TITLE, self.issue_title.as_deref().unwrap_or_default()),
            ],
        )
    }
}

#[cfg(test)]
mod tests;
