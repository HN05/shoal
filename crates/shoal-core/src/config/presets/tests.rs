use super::Preset;

#[test]
fn build_inputs_match_root_files_exactly_and_any_directory_after_a_glob() {
    let cases = [
        (Preset::Cargo, "Cargo.lock", true),
        (Preset::Cargo, "crates/a/Cargo.lock", false),
        (Preset::Cargo, "crates/a/Cargo.toml", true),
        (Preset::Cargo, "crates/a/Cargo.toml.rs", false),
        (Preset::Npm, "packages/web/package.json", true),
        (Preset::Npm, "packages/web/package-lock.json", false),
        (Preset::Go, "go.sum", false),
    ];
    for (preset, file, expected) in cases {
        assert_eq!(preset.reads_input(file), expected, "{preset:?} {file}");
    }
}
