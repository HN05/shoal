use proptest::test_runner::{Config, FileFailurePersistence, RngSeed};

const SEED: u64 = 0;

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
