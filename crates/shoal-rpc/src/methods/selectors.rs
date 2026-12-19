//! Parameters that name an item by its selector as text, such as `s12/t3`,
//! and deserialize to the number a `shoal-client` operation takes.
use std::{borrow::Cow, str::FromStr};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};
use shoal_protocol::{approvals::ApprovalNumber, edits::EditNumber, threads::ThreadNumber};

/// Declares a selector parameter that reads its number from text.
macro_rules! selector {
    ($name:ident($number:ty), $description:literal) => {
        #[doc = $description]
        #[derive(Debug, Clone, Copy)]
        pub struct $name(pub $number);

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                <$number>::from_str(&text)
                    .map(Self)
                    .map_err(serde::de::Error::custom)
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({"type": "string", "description": $description})
            }
        }
    };
}

selector!(
    ThreadSelector(ThreadNumber),
    "A thread's selector, such as `s12/t3`, or `t3` for a thread of the caller's own space."
);

selector!(
    ApprovalSelector(ApprovalNumber),
    "An approval request's selector, such as `s12/ap4`, or `ap4` for one of the caller's own space."
);

selector!(
    EditSelector(EditNumber),
    "An edit's number, such as `7` for one of the space the call names, or `3.12` for edit 12 of space 3."
);
