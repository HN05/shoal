//! The hub's claims on moved spaces, for the tests whose claims it takes.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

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

    fn claim_taken_over<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Claims::claim_taken_over(&Absent, id)
    }

    fn settle_move<'a>(
        &'a self,
        id: &'a SpaceId,
        machine: &'a MemberId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<bool>> {
        Claims::settle_move(&Absent, id, machine, ticket)
    }

    fn move_kept(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// A hub that takes every claim and counts the moves that kept their spaces
/// here.
#[derive(Clone, Default)]
pub(crate) struct CountsKeptMoves(pub(crate) Arc<AtomicUsize>);

impl Claims for CountsKeptMoves {
    fn claim_moved<'a>(
        &'a self,
        id: &'a SpaceId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Granted.claim_moved(id, ticket)
    }

    fn claim_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Granted.claim_space(id)
    }

    fn claim_taken_over<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Granted.claim_taken_over(id)
    }

    fn settle_move<'a>(
        &'a self,
        id: &'a SpaceId,
        machine: &'a MemberId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<bool>> {
        Granted.settle_move(id, machine, ticket)
    }

    fn move_kept(&self) -> BoxFuture<'_, ()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }
}
