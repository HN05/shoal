//! Checks each signed executable of a release that `directory` holds, as an
//! installer would: `cargo run -p shoal-release --example verify_release --
//! <directory> <version>`. With the `test-support` feature, a third argument
//! names a file of keys to trust instead of this build's.

use std::{env, fs, io, path::Path};

use anyhow::{Context as _, Result, bail};
use shoal_release::{Component, MANIFEST_ASSET, Manifest, SIGNATURES_ASSET, Target, TrustedKeys};

fn main() -> Result<()> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let (directory, version, keys) = match arguments.as_slice() {
        [directory, version] => (directory, version, TrustedKeys::embedded()),
        #[cfg(feature = "test-support")]
        [directory, version, keys] => (
            directory,
            version,
            TrustedKeys::parse(&fs::read_to_string(keys)?)?,
        ),
        _ => bail!("expected a directory and a version"),
    };
    let directory = Path::new(directory);
    let read = |name| fs::read(directory.join(name)).with_context(|| format!("read {name}"));
    let signatures = String::from_utf8(read(SIGNATURES_ASSET)?)?;
    let manifest = Manifest::verify(&read(MANIFEST_ASSET)?, &signatures, &keys)?;
    for component in [Component::Shoal, Component::Privileged] {
        for target in [Target::LinuxArm64, Target::LinuxX86_64] {
            let artifact = manifest.artifact(version, component, target)?;
            let name = artifact.asset();
            let file =
                fs::File::open(directory.join(name)).with_context(|| format!("open {name}"))?;
            artifact.copy_verified(file, &mut io::sink())?;
        }
    }
    Ok(())
}
