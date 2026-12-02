use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{decode, encode};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Outer {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    missing: Option<u64>,
    #[serde(flatten)]
    inner: Inner,
    tagged: Tagged,
    untagged: Vec<Untagged>,
    unit: Unit,
    value: serde_json::Value,
    id: uuid::Uuid,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Inner {
    count: i64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Tagged {
    Big { size: u64 },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Untagged {
    Number(u64),
    Text(String),
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Unit {
    Ping,
    Pong,
}

fn sample() -> Outer {
    Outer {
        name: "space".into(),
        missing: None,
        inner: Inner { count: -3 },
        tagged: Tagged::Big { size: u64::MAX },
        untagged: vec![Untagged::Number(7), Untagged::Text("seven".into())],
        unit: Unit::Pong,
        value: json!({"a": [1, -2, 2.5, null, true, "b"]}),
        id: uuid::Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef),
    }
}

#[test]
fn every_serde_attribute_the_protocol_uses_round_trips() {
    let value = sample();
    let decoded: Outer = decode(&encode(&value).unwrap()).unwrap();
    assert_eq!(decoded, value);
}

#[test]
fn a_struct_reads_as_a_map_of_its_named_fields() {
    let as_json: serde_json::Value = decode(&encode(&sample()).unwrap()).unwrap();
    assert_eq!(as_json, serde_json::to_value(sample()).unwrap());
}

#[test]
fn stream_bytes_go_raw() {
    let bytes = vec![0xff; 300];
    let frame = crate::hub::link::Frame::Data {
        stream: 1,
        data: bytes.clone(),
        up: false,
        compressed: false,
    };
    let encoded = encode(&frame).unwrap();
    assert!(encoded.len() < bytes.len() + 32, "{} bytes", encoded.len());
    assert!(encoded.windows(bytes.len()).any(|window| window == bytes));
    let decoded: crate::hub::link::Frame = decode(&encoded).unwrap();
    assert!(
        matches!(&decoded, crate::hub::link::Frame::Data { data, .. } if *data == bytes),
        "{decoded:?}"
    );
}
