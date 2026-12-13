use serde::{Deserialize, Deserializer, de::Visitor};

use super::typed::Typed;
use crate::config::machine::Machine;

impl Typed {
    pub(super) fn config_keys(&self) -> Vec<String> {
        let mut keys = self.settings().config_keys.clone();
        if self.repository.is_none() {
            keys.extend(machine_keys());
        }
        keys
    }
}

fn machine_keys() -> impl Iterator<Item = String> {
    let mut fields = MachineFields(&[]);
    let _ = Machine::deserialize(&mut fields);
    fields.0.iter().map(|key| format!("machine.{key}"))
}

// Serde gives the deserializer every accepted field, including those that
// serialization omits at their default value.
struct MachineFields(&'static [&'static str]);

impl<'de> Deserializer<'de> for &mut MachineFields {
    type Error = serde::de::value::Error;

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.0 = fields;
        self.deserialize_any(visitor)
    }

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("only reading field names"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}
