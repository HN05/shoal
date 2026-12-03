//! What the tests of packages share: a hub with machines, their reports
//! and the packages they send.
use std::sync::Arc;

use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::json;
use shoal_core::config::Config;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::directory::{Report, SpaceSummary};

use super::Sent;
use crate::{
    Hub,
    directory::Held,
    stand_in::{self, StandIn},
    streams::{Incoming, Outgoing},
    test_support::linked,
    time::UnixTime,
};

/// A hub, on `config`, that records the machines `members`.
pub(crate) async fn hub(root: &tempfile::TempDir, config: &str, members: &[&str]) -> Arc<Hub> {
    let hub = stand_in::hub(root, Config::from_toml(config).unwrap()).await;
    std::fs::create_dir_all(&hub.paths.state).unwrap();
    for (index, member) in members.iter().enumerate() {
        let member = MemberId::from((*member).to_owned());
        let key = URL_SAFE_NO_PAD.encode([index as u8; 32]);
        (hub.store)
            .write(move |tx| crate::test_support::record_machine(tx, member.as_str(), &key))
            .await
            .unwrap();
    }
    hub
}

fn summary(id: &str) -> SpaceSummary {
    serde_json::from_value(json!({
        "id": id, "number": 1, "name": id, "kind": "chat", "status": "working",
    }))
    .unwrap()
}

/// Record `member`'s report that it has the spaces `ids`.
pub(crate) async fn report(hub: &Hub, member: &str, ids: &[&str]) {
    let spaces = ids.iter().map(|id| summary(id)).collect();
    let member = MemberId::from(member.to_owned());
    (hub.record_report(
        &StandIn::default(),
        &member,
        Report::Whole(spaces),
        (Held::default(), None),
    ))
    .await
    .unwrap();
}

/// What the hub answers `member` sending `bytes` as its package of `space`,
/// once the hub ends the stream.
pub(crate) async fn send(hub: &Arc<Hub>, member: &str, space: &str, bytes: &[u8]) -> Result<()> {
    send_built(hub, (member, space), bytes, UnixTime::now()).await
}

/// What the hub answers `member` sending `bytes` as its package of `space`,
/// which it built at `built_at` by its own clock, once the hub ends the
/// stream.
pub(crate) async fn send_built(
    hub: &Arc<Hub>,
    (member, space): (&str, &str),
    bytes: &[u8],
    built_at: UnixTime,
) -> Result<()> {
    let sent = Sent {
        member: MemberId::from(member.to_owned()),
        space: SpaceId::from(space.to_owned()),
        built_at,
        arrived_at: UnixTime::now(),
        continuation: Default::default(),
        handed_over: false,
    };
    send_sent(hub, sent, bytes).await
}

/// What the hub answers `member` sending `bytes` as the package of `space`
/// it hands over, once the hub ends the stream.
pub(crate) async fn send_handed_over(
    hub: &Arc<Hub>,
    (member, space): (&str, &str),
    bytes: &[u8],
) -> Result<()> {
    let sent = Sent {
        member: MemberId::from(member.to_owned()),
        space: SpaceId::from(space.to_owned()),
        built_at: UnixTime::now(),
        arrived_at: UnixTime::now(),
        continuation: Default::default(),
        handed_over: true,
    };
    send_sent(hub, sent, bytes).await
}

/// What the hub answers the package `sent`, which holds `bytes`, once it
/// ends the stream.
async fn send_sent(hub: &Arc<Hub>, sent: Sent, bytes: &[u8]) -> Result<()> {
    let link = linked();
    let (mut answer, mut package): (Incoming, Outgoing) = link.opener.streams().open_duplex();
    let streams = (link.writer.streams(), answer.number());
    hub.keep_package(&StandIn::default(), sent, streams).await?;
    package.write(bytes).await.unwrap();
    package.end(None).await;
    while answer.next().await?.is_some() {}
    Ok(())
}

pub(crate) fn kept(hub: &Hub, space: &str) -> Option<Vec<u8>> {
    std::fs::read(hub.package_path(&SpaceId::from(space.to_owned()))).ok()
}

/// The placement on the machine `machine`, as a hand-over writes it back.
pub(crate) fn decision(machine: &str) -> shoal_protocol::hub::placement::Decision {
    shoal_protocol::hub::placement::Decision {
        machine: machine.into(),
        name: machine.into(),
        reason: shoal_schedule::placement::Reason::Local,
        policy: shoal_schedule::placement::Policy::Balanced,
        unanswered: None,
        skipped: Vec::new(),
        agent: None,
        waits: false,
    }
}
