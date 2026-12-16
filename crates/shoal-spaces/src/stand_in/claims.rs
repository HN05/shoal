//! The hub's claims on moved spaces, for the tests whose claims it takes.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::member_ids::MemberId;
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::{ClaimFailure, Claims};

/// A hub that takes every claim.
pub(crate) struct Granted;

impl Claims for Granted {
    fn claim_moved<'a>(
        &'a self,
        id: &'a SpaceId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Claims::claim_moved(&Absent, id, ticket)
    }

    fn claim_space<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn claim_taken_over<'a>(
        &'a self,
        id: &'a SpaceId,
        package_sequence: u64,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Claims::claim_taken_over(&Absent, id, package_sequence)
    }

    fn settle_move<'a>(
        &'a self,
        id: &'a SpaceId,
        machine: &'a MemberId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<bool>> {
        Claims::settle_move(&Absent, id, machine, ticket)
    }
}
