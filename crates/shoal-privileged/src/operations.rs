//! What an operation supplies to the service.
use std::{collections::BTreeMap, fmt::Debug};

use serde::{Serialize, de::DeserializeOwned};
use shoal_privileged_protocol::{OperationStatus, RunId};

/// Evidence of what the service manages for a user, by the run that made it.
pub type Records<R> = BTreeMap<RunId, R>;

/// The closed set of operations of a build. The service calls these for a
/// user its policy names, one run of the user at a time.
pub trait Operations: Send + Sync + 'static {
    /// What the policy lets a user use of each operation. It refuses unknown
    /// fields, so that a misspelt restriction grants nothing.
    type Grants: DeserializeOwned;
    /// What a caller may ask for, all of it untrusted. It names what the
    /// service manages by its record, never by a path or process ID.
    type Request: Debug + PartialEq + Serialize + DeserializeOwned;
    /// The exact effect and the identity of its target.
    type Plan: Debug + Clone + Serialize + DeserializeOwned;
    /// The identity of something the service made or verified, by which it
    /// recognizes that thing later.
    type Record: Debug + Serialize + DeserializeOwned;

    fn status(&self, grants: &Self::Grants) -> Vec<OperationStatus>;

    /// Decide the effect of the run `id` without causing any, or say why
    /// there is none. What the run makes can take its name from `id`, so that
    /// a later attempt finds it.
    fn plan(
        &self,
        user: &User<Self>,
        id: &RunId,
        request: &Self::Request,
    ) -> Result<Self::Plan, String>;

    /// Carry out a plan, which an earlier attempt may have carried out in
    /// part or in full. Check the user's grants again, and act on the very
    /// thing whose identity was checked, such as through a descriptor opened
    /// before the check. A name looked up again for the effect can lead to
    /// another thing by then, and the spec takes the two as one step.
    ///
    /// What a run makes stays out of its user's reach until its record
    /// exists, or a later attempt could record another thing they put in its
    /// place.
    fn perform(&self, user: &User<Self>, plan: &Self::Plan) -> Performed<Self::Record>;

    /// Whether carrying out `plan` adds a record. A full ledger refuses such
    /// a run, but still takes one that retires a record.
    fn adds_record(&self, plan: &Self::Plan) -> bool;

    /// Whether `record` stands for a protection that lasts only while the
    /// service runs.
    fn obliges(&self, record: &Self::Record) -> bool;
}

/// The user of a request, as the kernel names them, and what root's policy and
/// the service's ledger say of them.
pub struct User<'a, O: Operations + ?Sized> {
    pub uid: u32,
    pub grants: &'a O::Grants,
    pub records: &'a Records<O::Record>,
}

#[derive(Debug)]
pub enum Performed<R> {
    Done(Change<R>),
    /// The plan's target is gone or another thing by now. Nothing changed.
    Rejected(String),
    /// The effect may have happened. The run's next attempt settles it.
    Unsettled(String),
}

/// What a run leaves in the user's records.
#[derive(Debug)]
pub enum Change<R> {
    Made(R),
    Retired(RunId),
}
