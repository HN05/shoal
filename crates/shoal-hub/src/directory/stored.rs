//! The space's number stays in the record, beside its ID, so this release
//! reads it whichever release reported the space.
use anyhow::{Context as _, Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::hub::directory::SpaceSummary;
use shoal_store::Key;
use shoal_store::kinds::{Index, OnRemove, Reference};

use crate::kept_messages::{self, Kept};
use crate::members::record::HubMemberKind;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) ListingKind(StoredListing) kind hub_spaces {
        const REFERENCES: &'static [Reference<StoredListing>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |listing| Some(Key::new(listing.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredListing>] = &[LISTED_UNDER];

        fn key(listing: &StoredListing) -> Key {
            Key::new(listing.space_id.as_str())
        }

        fn space(listing: &StoredListing) -> Option<SpaceId> {
            Some(listing.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ListingWriter;
    samples = tests::listings();
}

shoal_store::stored_record! {
    pub(crate) CopyKind(StoredCopy) kind hub_space_copies {
        const REFERENCES: &'static [Reference<StoredCopy>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |copy| Some(Key::new(copy.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredCopy>] = &[COPIES_OF, COPIES_ON];

        fn key(copy: &StoredCopy) -> Key {
            copy_key(&copy.space_id, &copy.member_id)
        }

        fn space(copy: &StoredCopy) -> Option<SpaceId> {
            Some(copy.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = CopyWriter;
    samples = tests::copies();
}

pub(crate) const LISTED_UNDER: Index<StoredListing> = Index {
    name: "by_member",
    key: |listing| Some(Key::new(listing.member_id.as_str())),
};

pub(crate) const COPIES_OF: Index<StoredCopy> = Index {
    name: "by_space",
    key: |copy| Some(Key::new(copy.space_id.as_str())),
};

pub(crate) const COPIES_ON: Index<StoredCopy> = Index {
    name: "by_member",
    key: |copy| Some(Key::new(copy.member_id.as_str())),
};

pub(crate) fn copy_key(id: &SpaceId, member: &MemberId) -> Key {
    Key::of(&[id.as_str(), member.as_str()])
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredListing {
    pub(crate) space_id: SpaceId,
    pub(crate) member_id: MemberId,
    pub(crate) number: SpaceNumber,
    pub(crate) summary: Kept,
    pub(crate) reported_at: UnixTime,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCopy {
    pub(crate) space_id: SpaceId,
    pub(crate) member_id: MemberId,
    pub(crate) number: SpaceNumber,
    pub(crate) summary: Kept,
    pub(crate) since: UnixTime,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) handed_over: bool,
}

const ID: &str = "id";
const NUMBER: &str = "number";

#[derive(Clone)]
pub(super) struct Stored {
    pub(super) number: SpaceNumber,
    pub(super) summary: Kept,
}

impl Stored {
    pub(super) fn of(space: &SpaceSummary) -> Result<Self> {
        let Value::Object(mut fields) = serde_json::to_value(space)? else {
            bail!("a space summary is no JSON object");
        };
        for column in [ID, NUMBER] {
            ensure!(
                fields.remove(column).is_some(),
                "a space summary has no field {column}"
            );
        }
        Ok(Self {
            number: space.number,
            summary: kept_messages::keep(&fields)?,
        })
    }

    pub(super) fn summary(&self, id: &SpaceId) -> Result<SpaceSummary> {
        let mut fields: Map<String, Value> =
            kept_messages::take(&self.summary).context("read a space summary the hub kept")?;
        fields.insert(ID.to_owned(), serde_json::to_value(id)?);
        fields.insert(NUMBER.to_owned(), serde_json::to_value(self.number)?);
        serde_json::from_value(Value::Object(fields)).context("read a space summary the hub kept")
    }
}

impl StoredListing {
    pub(super) fn stored(&self) -> Stored {
        Stored {
            number: self.number,
            summary: self.summary.clone(),
        }
    }
}

impl StoredCopy {
    pub(super) fn stored(&self) -> Stored {
        Stored {
            number: self.number,
            summary: self.summary.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
