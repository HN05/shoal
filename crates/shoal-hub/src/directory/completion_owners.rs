use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::numbering::Revision;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::members::record::HubMemberKind;

shoal_store::stored_record! {
    pub(crate) CompletionOwnerKind(CompletionOwner) kind hub_completion_owners {
        const REFERENCES: &'static [Reference<CompletionOwner>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |owner| Some(Key::new(owner.member_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(owner: &CompletionOwner) -> Key {
            Key::new(owner.space_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = CompletionOwnerWriter;
    samples = vec![CompletionOwner {
        space_id: SpaceId::from("gone".to_owned()),
        member_id: MemberId::from("laptop".to_owned()),
        claimed_in: Revision::default(),
    }];
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct CompletionOwner {
    space_id: SpaceId,
    member_id: MemberId,
    claimed_in: Revision,
}

pub(super) fn transfer(tx: &Write<'_>, id: &SpaceId, member: &MemberId) {
    super::records::invalidate_completion(tx, id);
    crate::notices::ownership::resume(tx, id, member);
    tx.put(
        &CompletionOwnerWriter::new(),
        CompletionOwner {
            space_id: id.clone(),
            member_id: member.clone(),
            claimed_in: super::space_claims::latest_revision(&tx.state()),
        },
    );
}

pub(super) fn accepts(state: &State, id: &SpaceId, member: &MemberId) -> bool {
    match state.get::<CompletionOwnerKind>(&Key::new(id.as_str())) {
        Some(owner) => &owner.member_id == member,
        None => super::records::holder(state, id).is_none_or(|owner| &owner == member),
    }
}

pub(super) fn restored_offline(state: &State, id: &SpaceId, member: &MemberId) -> bool {
    super::space_claims::claimant(state, id).is_none() && !accepts(state, id, member)
}

pub(super) fn discard_stale(
    state: &State,
    member: &MemberId,
    heard: Option<Revision>,
    completed: &mut Vec<SpaceId>,
) -> bool {
    let count = completed.len();
    completed.retain(|id| {
        let owner = state.get::<CompletionOwnerKind>(&Key::new(id.as_str()));
        owner.is_none_or(|owner| {
            &owner.member_id != member || heard.is_some_and(|reply| reply > owner.claimed_in)
        })
    });
    completed.len() != count
}
