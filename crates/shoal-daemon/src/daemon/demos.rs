//! Streams to running demos, which `shoal-demos` records, and what that
//! crate needs of the rest of the daemon.
mod executions;
mod starts;
mod streaming;

#[cfg(test)]
mod tests;
