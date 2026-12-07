//! The latest package of each space of an intermittent machine, which the
//! hub keeps so another machine can continue the space while its own is
//! gone.
mod announcing;
pub(crate) mod dark;
mod drops;
mod handing_over;
pub(crate) mod handovers;
mod keeping;
mod kept;
mod retiring;
mod sending;
pub(crate) mod takeovers;

pub(crate) use dark::{DarkMachines, forget as forget_dark};
pub(crate) use handing_over::HandingOver;
#[cfg(test)]
pub(crate) use handing_over::handing_samples;
#[cfg(test)]
pub(crate) use handovers::handover_samples;
pub(crate) use handovers::{Handover, Handovers};
pub(crate) use keeping::{Continuation, Kept, Sent, built_at_of, revoked};
#[cfg(test)]
pub(crate) use kept::kept_samples;
pub(crate) use kept::{KeptPackage, listed};
pub(crate) use sending::Sends;
#[cfg(test)]
pub(crate) use sending::sends_samples;

#[cfg(test)]
pub(crate) mod tests;
