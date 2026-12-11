//! The gate's prompt. Its opening is the same for every session of a space,
//! so a new session reuses the cache.
use shoal_selectors::Selector;
use std::fmt::Write as _;

use crate::config::gate::GateRules;
use shoal_ids::space_ids::SpaceNumber;

const INSTRUCTIONS: &str = include_str!("instructions.md");

const BODY_LIMIT: usize = 4000;

const LOG_LIMIT: usize = 16_000;

pub struct Space<'a> {
    pub number: SpaceNumber,
    pub name: &'a str,
    pub kind: &'a str,
    pub mode: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub items: &'a [String],
}

pub struct Request<'a> {
    pub title: &'a str,
    pub target: &'a str,
    pub reason: &'a str,
    pub specification: &'a str,
    pub commits: Option<&'a str>,
    pub warnings: &'a [String],
    pub items: Option<&'a [String]>,
}

pub fn opening(rules: &GateRules, space: &Space) -> String {
    let mut text = INSTRUCTIONS.trim_end().to_owned();
    text.push_str("\n\n## The repository's rules\n\n");
    match rules.instructions.is_empty() {
        true => text.push_str("None beyond the instructions above.\n"),
        false => {
            for instruction in &rules.instructions {
                let _ = writeln!(text, "{}\n", instruction.trim_end());
            }
        }
    }
    text.push_str("\n## Cases you pass to the user\n\n");
    match rules.escalate.is_empty() {
        true => text.push_str("None: decide every request yourself.\n"),
        false => {
            for case in &rules.escalate {
                let _ = writeln!(text, "- {case}");
            }
        }
    }
    let _ = write!(
        text,
        "\n## The space\n\n{} {}, {}",
        space.kind,
        Selector::from(space.number),
        space.name
    );
    if let Some(mode) = space.mode {
        let _ = write!(text, ", in mode {mode}");
    }
    if let Some(branch) = space.branch {
        let _ = write!(text, ", on branch {branch}");
    }
    text.push_str(".\n\n### Its issues and PRs\n\n");
    match space.items.is_empty() {
        true => text.push_str("None are linked.\n"),
        false => text.push_str(&space.items.join("\n")),
    }
    text
}

pub fn request(request: &Request) -> String {
    let mut text = format!(
        "## Request {}\n\nTarget: {}\nThe agent's reason: {}\n\n```json\n{}\n```\n",
        request.title,
        request.target,
        match request.reason {
            "" => "none given",
            reason => reason,
        },
        request.specification
    );
    if let Some(commits) = request.commits {
        let commits = match commits.trim() {
            "" => "None.",
            commits => shoal_text::prefix_bytes(commits, LOG_LIMIT),
        };
        let _ = write!(text, "\n### Its commits\n\n```\n{commits}\n```\n");
    }
    if let Some(items) = request.items {
        text.push_str("\n### The space's issues and PRs now\n\n");
        match items.is_empty() {
            true => text.push_str("None are linked.\n"),
            false => text.push_str(&items.join("\n")),
        }
    }
    if !request.warnings.is_empty() {
        text.push_str("\n### What Shoal finds missing\n\n");
        for warning in request.warnings {
            let _ = writeln!(text, "- {warning}");
        }
    }
    text.push_str("\nDecide it, returning the verdict the output schema describes.\n");
    text
}

pub fn misquoted(quoted: &str) -> String {
    format!(
        "Your escalation quoted {quoted:?}, which is not one of the cases listed for passing a \
         request to the user. Quote one of them word for word, or allow or deny the request."
    )
}

pub fn item(
    relation: &str,
    details: &crate::forge::activity::view::Details,
    url: &crate::forge::items::reference::ItemRef,
) -> String {
    let mut text = format!(
        "{} {} ({relation}, {}): {url}\nLabels: {}\n",
        url.selector(),
        details.title,
        details.state,
        match details.labels.is_empty() {
            true => "none".to_owned(),
            false => details.labels.join(", "),
        }
    );
    if let Some(pr) = &details.pr {
        let checks = (pr.checks.iter())
            .map(|check| format!("{}: {}", check.name, check.result))
            .collect::<Vec<_>>();
        let _ = writeln!(
            text,
            "Head {} into {}{}; checks: {}; review: {}",
            pr.head,
            pr.base,
            if pr.draft { ", draft" } else { "" },
            match checks.is_empty() {
                true => "none".to_owned(),
                false => checks.join(", "),
            },
            pr.review.map_or("none", |review| review.as_str())
        );
    }
    let _ = writeln!(
        text,
        "\n{}\n",
        shoal_text::prefix_bytes(details.body.trim(), BODY_LIMIT)
    );
    text
}

#[cfg(test)]
mod tests;
