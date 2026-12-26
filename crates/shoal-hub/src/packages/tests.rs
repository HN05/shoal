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
    time::UnixTime,
};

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
    serde_json::from_value(json!({"id": id, "number": 1, "name": id, "parent": shoal_ids::space_ids::SpaceId::ROOT, "status": "working"})).unwrap()
}

pub(crate) async fn report(hub: &Hub, member: &str, ids: &[&str]) {
    let spaces = ids.iter().map(|id| summary(id)).collect();
    let member = MemberId::from(member.to_owned());
    (hub.record_report(
        &StandIn::default(),
        (&member, Report::Whole(spaces), 0),
        (Held::default(), None),
        None,
    ))
    .await
    .unwrap();
}

pub(crate) async fn send(hub: &Arc<Hub>, member: &str, space: &str, bytes: &[u8]) -> Result<()> {
    send_built(hub, (member, space), bytes, UnixTime::now()).await
}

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

async fn send_sent(hub: &Arc<Hub>, sent: Sent, bytes: &[u8]) -> Result<()> {
    let (asked, answering) = crate::streams::exchange();
    let (mut answer, mut package) = asked.duplex();
    hub.keep_package(&StandIn::default(), sent, answering)
        .await?;
    package.write(bytes).await.unwrap();
    package.end(None).await;
    while answer.next().await?.is_some() {}
    Ok(())
}

pub(crate) fn kept(hub: &Hub, space: &str) -> Option<Vec<u8>> {
    std::fs::read(hub.package_path(&SpaceId::from(space.to_owned()))).ok()
}

pub(crate) fn decision(machine: &str) -> shoal_protocol::hub::placement::Decision {
    shoal_protocol::hub::placement::Decision {
        machine: machine.into(),
        name: machine.into(),
        reason: shoal_protocol::placement::Reason::Local,
        policy: shoal_protocol::placement::Policy::Balanced,
        unanswered: None,
        skipped: Vec::new(),
        agent: None,
    }
}

mod held;
