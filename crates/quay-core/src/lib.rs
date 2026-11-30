//! Quay's core: the model every Quay client renders. It does no I/O and
//! runs no async runtime. `docs/design/quay.md` describes Quay.
#[cfg(test)]
mod fixtures;
pub mod replica;
pub mod writes;
