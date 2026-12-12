use super::*;

#[test]
fn an_image_s_short_and_full_names_are_one_name() {
    for (name, full) in [
        ("rust", "docker.io/library/rust:latest"),
        ("rust:1.85", "docker.io/library/rust:1.85"),
        ("docker.io/library/rust:1.85", "docker.io/library/rust:1.85"),
        ("team/ci:2", "docker.io/team/ci:2"),
        ("ghcr.io/team/ci", "ghcr.io/team/ci:latest"),
        ("localhost:5000/ci:2", "localhost:5000/ci:2"),
        ("localhost/ci", "localhost/ci:latest"),
        ("rust@sha256:abc", "docker.io/library/rust@sha256:abc"),
        (
            "rust:1.85@sha256:abc",
            "docker.io/library/rust:1.85@sha256:abc",
        ),
    ] {
        assert_eq!(canonical_image(name), full, "{name}");
    }
}

#[test]
fn a_job_in_another_image_than_the_seed_s_or_without_one_differs() {
    assert!(!differs(Some("rust:1.85"), "docker.io/library/rust:1.85"));
    assert!(differs(Some("rust:1.85"), "rust:1.86"));
    assert!(differs(None, "rust:1.85"));
}

#[test]
fn the_message_names_both_images_and_the_key() {
    let message = mismatch_message("rust", Some("rust:1.85"), "rust:1.86");
    for fragment in [
        "rust:1.85",
        "rust:1.86",
        "`[setup.seed] image`",
        "may not fit",
    ] {
        assert!(message.contains(fragment), "{message}");
    }
    let unset = mismatch_message("rust", None, "rust:1.86");
    assert!(unset.contains("without the seed"), "{unset}");
}
