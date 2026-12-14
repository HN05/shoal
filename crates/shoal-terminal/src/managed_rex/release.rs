use std::{
    env::consts::{ARCH, OS},
    path::Path,
    process::Command,
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use sha2::{Digest, Sha256};
use shoal_http::{Client, Method, read_body};
use shoal_subprocess::checked_output;

pub(super) const PACKAGE: &str = if cfg!(target_os = "macos") {
    "release.dmg"
} else {
    "release.tar.gz"
};

pub(super) struct Release {
    pub url: String,
    pub archive: String,
    pub binary: String,
    pub compatible: Vec<String>,
}

pub(super) fn pinned() -> Result<Release> {
    let revision = "fd6318a2a8b1aeb29f554dc25d55aaaa8febbdb0";
    let linux = |arch| {
        format!(
            "https://dl.superlogical.com/releases/rex/stable/{revision}/rex-linux-{arch}.tar.gz"
        )
    };
    Ok(match (OS, ARCH) {
        ("linux", "x86_64") => Release {
            url: linux("amd64"),
            archive: "5edbd023e837b88cc376b547ac0c8408091930ba61cb941e5b429da1e22a19ac".into(),
            compatible: vec![],
            binary: "302dffb09e4e0eb955bbc43119cf75357cc2955008f6137c1d690d15ebd8a32f".into(),
        },
        ("linux", "aarch64") => Release {
            url: linux("arm64"),
            archive: "8668f9a895c444e18c6df83094e290cdb920c5ae7cbc92eb4d3e12fc10d05cea".into(),
            compatible: vec![],
            binary: "cfaf772e5aeb287a3ed871efe7cdea42ef73829888110de8047df97567486535".into(),
        },
        ("macos", "x86_64" | "aarch64") => Release {
            url: "https://dl.superlogical.com/public/rex-app/stable/Rex-1.0.0-2275.dmg".into(),
            archive: "6c3919eec1b5cca825a98fcbbcc49369d9663ae091cf3ec81db4a14d40a46dbd".into(),
            compatible: vec![],
            binary: "1f463c4dd20eb1c263bdfe63fa664b276b28b3bdefe684c9168c5d2da318f651".into(),
        },
        _ => bail!("Shoal has no Rex server for {OS} {ARCH}"),
    })
}

pub(super) async fn download(client: &Client, url: &str) -> Result<Vec<u8>> {
    let request = client
        .request(Method::GET, url)
        .timeout(Duration::from_secs(180))
        .build()?;
    let response = client.send(request).await?.error_for_status()?;
    Ok(read_body(response, 100 * 1024 * 1024).await?)
}

pub(super) fn verify(bytes: &[u8], expected: &str) -> Result<()> {
    let actual = hex::encode(Sha256::digest(bytes));
    ensure!(
        actual == expected,
        "Rex checksum mismatch, expected {expected}, got {actual}"
    );
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn extract(dir: &Path) -> Result<()> {
    checked_output(
        "tar",
        Command::new("tar")
            .current_dir(dir)
            .args(["-xzf", PACKAGE, "rex"])
            .output(),
    )?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn extract(dir: &Path) -> Result<()> {
    let mount = dir.canonicalize()?.join("volume");
    std::fs::create_dir(&mount)?;
    let hdiutil = |args: &[&str]| {
        checked_output(
            "hdiutil",
            Command::new("/usr/bin/hdiutil")
                .current_dir(dir)
                .args(args)
                .arg(&mount)
                .output(),
        )
    };
    hdiutil(&[
        "attach",
        PACKAGE,
        "-readonly",
        "-nobrowse",
        "-noautoopen",
        "-mountpoint",
    ])?;
    let server = mount.join("Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex");
    let copied = std::fs::copy(server, dir.join("rex"));
    hdiutil(&["detach"])?;
    copied?;
    Ok(())
}
