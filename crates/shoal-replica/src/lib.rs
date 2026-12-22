//! The catch-up session of a replica of other machines' protocol records,
//! without I/O: the cursors it keeps, whether a source resumes or sends a
//! snapshot, and how current each machine's records are. See
//! `docs/design/hub.md#replicas-of-other-machines`.
pub mod catch_up;
pub mod kinds;
pub mod session;

#[cfg(test)]
mod specs;
