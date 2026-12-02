//! The configuration every property test runs with, so that CI repeats each
//! run. `docs/design/states.md` says which functions get property tests.
use proptest::test_runner::{Config, FileFailurePersistence, RngSeed};

/// The seed of every run that `PROPTEST_RNG_SEED` does not replace.
const SEED: u64 = 0;

/// Proptest's fixed number of cases, from [`SEED`] unless
/// `PROPTEST_RNG_SEED` names another seed to search with. A failure prints
/// the smallest input it shrank to, and keeps that case in a
/// `.proptest-regressions` file beside the test's source, which every later
/// run tries first.
pub fn config() -> Config {
    let default = Config::default();
    let rng_seed = match default.rng_seed {
        RngSeed::Random => RngSeed::Fixed(SEED),
        given => given,
    };
    let persistence = FileFailurePersistence::WithSource("proptest-regressions");
    Config {
        rng_seed,
        failure_persistence: Some(Box::new(persistence)),
        ..default
    }
}
