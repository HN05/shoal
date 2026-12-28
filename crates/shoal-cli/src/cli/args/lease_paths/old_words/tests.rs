use clap::Parser as _;

use super::*;
use crate::cli::Cli;

#[test]
fn a_kind_word_is_refused_with_the_path_to_use() {
    for (old, path) in [
        ("shoal acquire port web --port 3001", "acquire ports/web"),
        ("shoal --json release port web", "release ports/web"),
        ("shoal acquire sim --queue", "acquire sims"),
        (
            "shoal acquire resource devices --name tests",
            "acquire resources/devices/tests",
        ),
        (
            "shoal release resource --space s12 --name=tests devices",
            "release resources/devices/tests",
        ),
        (
            "shoal release resource --name tests",
            "release resources/POOL/tests",
        ),
        (
            "shoal release resource devices",
            "release resources/devices",
        ),
        ("shoal release sim --name tests", "release sims/tests"),
        (
            "shoal acquire sim --queue --name tests",
            "acquire sims/tests",
        ),
        ("shoal release repo server", "release repos/server"),
        ("shoal acquire secret TOKEN", "acquire secrets/TOKEN"),
        ("shoal release hold s3/t2", "release s3/t2"),
    ] {
        assert!(Cli::try_parse_from(old.split(' ')).is_err(), "{old}");
        let expected = format!("shoal {path}");
        assert_eq!(with_path(old.split(' ')), Some(expected), "{old}");
    }
    for other in ["shoal acquire ports/web", "shoal release", "shoal link i42"] {
        assert_eq!(with_path(other.split(' ')), None, "{other}");
    }
}
