use std::io::{self, ErrorKind, Read};

use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use ring::{
    digest::{SHA256, digest},
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair as _},
};
use serde_json::json;

use super::*;

const VERSION: &str = "1.2.3";
const EVERY_ARTIFACT: [(Component, Target); 4] = [
    (Component::Shoal, Target::LinuxArm64),
    (Component::Shoal, Target::LinuxX86_64),
    (Component::Privileged, Target::LinuxArm64),
    (Component::Privileged, Target::LinuxX86_64),
];

struct Signer {
    name: &'static str,
    pair: Ed25519KeyPair,
}

impl Signer {
    fn new(name: &'static str) -> Self {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap();
        Self { name, pair }
    }

    fn public(&self) -> String {
        BASE64.encode(self.pair.public_key())
    }

    fn trusted(&self) -> String {
        format!("{} {}\n", self.name, self.public())
    }

    fn sign(&self, manifest: &[u8]) -> String {
        let signature = self.pair.sign(manifest);
        format!("{} {}\n", self.public(), BASE64.encode(signature))
    }
}

fn keys(signers: &[&Signer]) -> TrustedKeys {
    let text: String = signers.iter().map(|signer| signer.trusted()).collect();
    TrustedKeys::read(&text).unwrap()
}

fn executable(component: &str, target: &str) -> Vec<u8> {
    format!("{component} for {target}").into_bytes()
}

fn entry(component: &str, target: &str) -> serde_json::Value {
    let bytes = executable(component, target);
    json!({
        "component": component,
        "target": target,
        "asset": format!("{component}-{target}"),
        "size": bytes.len(),
        "sha256": hex::encode(digest(&SHA256, &bytes)),
    })
}

fn release() -> serde_json::Value {
    let artifacts: Vec<_> = ["shoal", "shoal-privileged"]
        .into_iter()
        .flat_map(|component| {
            ["aarch64-unknown-linux-musl", "x86_64-unknown-linux-musl"]
                .map(|target| entry(component, target))
        })
        .collect();
    json!({"format": 1, "version": VERSION, "artifacts": artifacts})
}

fn verified(manifest: &serde_json::Value) -> Result<Manifest> {
    let signer = Signer::new("test");
    let manifest = manifest.to_string();
    let signatures = signer.sign(manifest.as_bytes());
    Manifest::verify(manifest.as_bytes(), &signatures, &keys(&[&signer]))
}

fn refusal<T: std::fmt::Debug>(result: Result<T>) -> String {
    format!("{:#}", result.unwrap_err())
}

#[test]
fn every_signed_executable_is_copied() -> Result<()> {
    let manifest = verified(&release())?;
    for (component, target) in EVERY_ARTIFACT {
        let artifact = manifest.artifact(VERSION, component, target)?;
        let bytes = executable(component.id(), target.triple());
        let mut copy = Vec::new();
        artifact.copy_verified(bytes.as_slice(), &mut copy)?;
        assert_eq!(copy, bytes);
    }
    Ok(())
}

#[test]
fn altered_swapped_cut_and_extended_executables_are_refused() -> Result<()> {
    let manifest = verified(&release())?;
    let arm = "aarch64-unknown-linux-musl";
    let artifact = manifest.artifact(VERSION, Component::Privileged, Target::LinuxArm64)?;
    let signed = executable("shoal-privileged", arm);
    let mut altered = signed.clone();
    altered[0] ^= 1;
    let mut extended = signed.clone();
    extended.push(b'!');
    for (case, bytes) in [
        ("altered", altered),
        ("another component", executable("shoal", arm)),
        (
            "another architecture",
            executable("shoal-privileged", "x86_64-unknown-linux-musl"),
        ),
        ("cut", signed[..signed.len() - 1].to_vec()),
        ("extended", extended),
        ("empty", Vec::new()),
    ] {
        let mut copy = Vec::new();
        let refused = refusal(artifact.copy_verified(bytes.as_slice(), &mut copy));
        assert!(
            refused.contains("is not the signed executable"),
            "{case}: {refused}"
        );
        assert!(copy.len() <= signed.len(), "{case} copied {}", copy.len());
    }
    Ok(())
}

/// Fails every other read with `error`, and reads `bytes` between them.
struct Failing<'a> {
    bytes: &'a [u8],
    error: ErrorKind,
    failed: bool,
}

impl Read for Failing<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.failed = !self.failed;
        if self.failed {
            return Err(self.error.into());
        }
        self.bytes.read(buffer)
    }
}

#[test]
fn an_interrupted_read_is_retried_to_the_end() -> Result<()> {
    let artifact = verified(&release())?.artifact(VERSION, Component::Shoal, Target::LinuxArm64)?;
    let bytes = executable("shoal", "aarch64-unknown-linux-musl");
    let source = Failing {
        bytes: &bytes,
        error: ErrorKind::Interrupted,
        failed: false,
    };
    let mut copy = Vec::new();
    artifact.copy_verified(source, &mut copy)?;
    assert_eq!(copy, bytes);
    Ok(())
}

#[test]
fn a_failed_read_names_the_executable() -> Result<()> {
    let artifact = verified(&release())?.artifact(VERSION, Component::Shoal, Target::LinuxArm64)?;
    let bytes = executable("shoal", "aarch64-unknown-linux-musl");
    // The first read fails, or only the one that looks for more than the
    // signed size.
    for failed in [false, true] {
        let source = Failing {
            bytes: &bytes,
            error: ErrorKind::PermissionDenied,
            failed,
        };
        let refused = refusal(artifact.copy_verified(source, &mut io::sink()));
        let named = format!("read {}: ", artifact.asset());
        assert!(refused.starts_with(&named), "{refused}");
    }
    Ok(())
}

#[test]
fn another_version_is_refused() -> Result<()> {
    let refused =
        refusal(verified(&release())?.artifact("1.2.4", Component::Shoal, Target::LinuxArm64));
    assert_eq!(refused, "the signed release is version 1.2.3, not 1.2.4");
    Ok(())
}

#[test]
fn a_release_signs_each_component_and_target_once() -> Result<()> {
    let mut lacking = release();
    lacking["artifacts"].as_array_mut().unwrap().remove(3);
    let refused =
        refusal(verified(&lacking)?.artifact(VERSION, Component::Privileged, Target::LinuxX86_64));
    assert_eq!(
        refused,
        "release 1.2.3 signs no shoal-privileged for x86_64-unknown-linux-musl"
    );

    let mut twice = release();
    let again = twice["artifacts"][0].clone();
    twice["artifacts"].as_array_mut().unwrap().push(again);
    let refused =
        refusal(verified(&twice)?.artifact(VERSION, Component::Shoal, Target::LinuxArm64));
    assert!(refused.contains("more than one shoal for"), "{refused}");
    Ok(())
}

#[test]
fn only_a_trusted_keys_signature_of_these_bytes_verifies() {
    let trusted = Signer::new("trusted");
    let stranger = Signer::new("stranger");
    let manifest = release().to_string().into_bytes();
    let keys = keys(&[&trusted]);
    let mut altered = manifest.clone();
    *altered.last_mut().unwrap() = b' ';
    let unsigned = "no trusted release key signed the manifest";
    let mismatched = "the signature by release key trusted does not match the manifest";
    for (case, signatures, expected) in [
        ("missing", String::new(), unsigned),
        ("untrusted", stranger.sign(&manifest), unsigned),
        (
            "by another key under this one",
            stranger
                .sign(&manifest)
                .replace(&stranger.public(), &trusted.public()),
            mismatched,
        ),
        ("of other bytes", trusted.sign(&altered), mismatched),
        (
            "not base64",
            format!("{} ?\n", trusted.public()),
            mismatched,
        ),
    ] {
        let refused = refusal(Manifest::verify(&manifest, &signatures, &keys));
        assert_eq!(refused, expected, "{case}");
    }
    let signatures = trusted.sign(&manifest);
    assert!(Manifest::verify(&manifest, &signatures, &keys).is_ok());
    assert_eq!(
        refusal(Manifest::verify(&altered, &signatures, &keys)),
        mismatched
    );
}

#[test]
fn a_release_signed_by_an_old_and_a_new_key_verifies_with_either() -> Result<()> {
    let (old, new) = (Signer::new("old"), Signer::new("new"));
    let manifest = release().to_string().into_bytes();
    let signatures = old.sign(&manifest) + &new.sign(&manifest);
    for trusted in [keys(&[&old]), keys(&[&new]), keys(&[&old, &new])] {
        Manifest::verify(&manifest, &signatures, &trusted)?;
    }
    let retired = refusal(Manifest::verify(
        &manifest,
        &old.sign(&manifest),
        &keys(&[&new]),
    ));
    assert_eq!(retired, "no trusted release key signed the manifest");
    Ok(())
}

#[test]
fn a_build_without_keys_trusts_no_release() -> Result<()> {
    let signer = Signer::new("test");
    let manifest = release().to_string().into_bytes();
    let refused = refusal(Manifest::verify(
        &manifest,
        &signer.sign(&manifest),
        &TrustedKeys::read("# none yet\n")?,
    ));
    assert_eq!(refused, "this build trusts no release key");
    Ok(())
}

#[test]
fn later_releases_may_add_fields_and_components_but_not_change_the_format() -> Result<()> {
    let mut later = release();
    later["notes"] = json!("new");
    let mut added = entry("shoal-other", "riscv64gc-unknown-linux-musl");
    added["notes"] = json!("new");
    later["artifacts"].as_array_mut().unwrap().push(added);
    verified(&later)?.artifact(VERSION, Component::Shoal, Target::LinuxArm64)?;

    let changed = json!({"format": 2, "releases": []});
    assert_eq!(
        refusal(verified(&changed)),
        "the release manifest has format 2, and this build reads 1"
    );
    Ok(())
}

#[test]
fn the_embedded_keys_can_be_read() {
    TrustedKeys::embedded();
}

#[test]
fn unusable_trusted_keys_are_refused() {
    let key = Signer::new("test").trusted();
    for (text, expected) in [
        (key.repeat(2), "two trusted keys are named test"),
        (
            "test AAAA\n".to_owned(),
            "trusted key test is not an Ed25519 public key",
        ),
        ("AAAA\n".to_owned(), "a trusted key has no name"),
    ] {
        assert_eq!(refusal(TrustedKeys::read(&text)), expected);
    }
}

/// `scripts/test_release_signing.py` checks that the script still writes this
/// manifest for these executables.
#[test]
fn the_release_scripts_output_verifies() -> Result<()> {
    let keys = TrustedKeys::read(include_str!("tests/fixtures/trusted-keys.txt"))?;
    let manifest = Manifest::verify(
        include_bytes!("tests/fixtures/release-manifest.json"),
        include_str!("tests/fixtures/release-manifest.sig"),
        &keys,
    )?;
    for (component, target) in EVERY_ARTIFACT {
        let artifact = manifest.artifact(VERSION, component, target)?;
        let bytes = format!("binary {}", artifact.asset());
        artifact.copy_verified(bytes.as_bytes(), &mut io::sink())?;
    }
    Ok(())
}
