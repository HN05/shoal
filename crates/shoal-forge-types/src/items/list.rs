use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::{capability::Capability, items::item::ItemState};

states!(StateFilter: ValueEnum {
    Open => "open",
    Closed => "closed",
    All => "all",
});

states!(Matching: ValueEnum {
    Keyword => "keyword",
    Meaning => "meaning",
    Both => "both",
});

pub const MAX_LIMIT: usize = 1000;

const PICKER_LIMIT: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Search {
    pub state: StateFilter,
    pub labels: Vec<String>,
    pub author: Option<String>,
    pub text: Option<String>,
    pub matching: Matching,
    pub limit: usize,
}

impl Search {
    pub fn picker() -> Self {
        Self::open(PICKER_LIMIT)
    }

    pub fn labelled(label: &str) -> Self {
        Self {
            labels: vec![label.to_owned()],
            ..Self::open(MAX_LIMIT)
        }
    }

    pub fn every_open() -> Self {
        Self::open(MAX_LIMIT)
    }

    fn open(limit: usize) -> Self {
        Self {
            state: StateFilter::Open,
            labels: Vec::new(),
            author: None,
            text: None,
            matching: Matching::Keyword,
            limit,
        }
    }

    pub fn includes(&self, state: ItemState) -> bool {
        match self.state {
            StateFilter::Open => state == ItemState::Open,
            StateFilter::Closed => state != ItemState::Open,
            StateFilter::All => true,
        }
    }

    pub fn check(&self) -> Result<()> {
        ensure!(
            (1..=MAX_LIMIT).contains(&self.limit),
            "the limit must be between 1 and {MAX_LIMIT}"
        );
        let blank = |text: &str| text.trim().is_empty();
        ensure!(
            !self.labels.iter().any(|label| blank(label))
                && !self.author.as_deref().is_some_and(blank)
                && !self.text.as_deref().is_some_and(blank),
            "a label, author or search text cannot be empty"
        );
        Ok(())
    }

    pub fn matched_by(&self) -> Matching {
        match self.text {
            Some(_) => self.matching,
            None => Matching::Keyword,
        }
    }

    pub fn needs(&self) -> Vec<Capability> {
        let labels = (!self.labels.is_empty()).then_some(Capability::Labels);
        let meaning = (self.matched_by() == Matching::Meaning).then_some(Capability::MeaningSearch);
        labels.into_iter().chain(meaning).collect()
    }
}

#[cfg(test)]
mod tests;
