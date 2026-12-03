//! The latest package of each space of an intermittent machine, which the
//! hub keeps so another machine can continue the space while its own is
//! gone.
mod announcing;
mod dark;
mod drops;
mod handing_over;
mod handovers;
mod keeping;
mod retiring;
mod sending;
pub(crate) mod takeovers;

pub(crate) use dark::{DarkMachines, forget as forget_dark};
pub(crate) use handing_over::OwnReleases;
pub(crate) use handovers::Handovers;
pub(crate) use keeping::{
    Continuation, Kept, PackageRecord, Sent, built_at_of, forget, forget_unlisted,
};
pub(crate) use sending::Sends;
#[cfg(test)]
pub(crate) use sending::sends_samples;

#[cfg(test)]
pub(crate) mod tests;
