use std::{
    env::consts::{ARCH, OS},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use shoal_http::{Client, Method, read_body};
use shoal_subprocess::checked_output;
use std::{
    fs,
    io::{self, Read},
    ops::Range,
    path::Path,
    process::Command,
};

#[derive(Clone)]
pub(super) enum Package {
    Tar,
    DiskImage {
        streams: Range<usize>,
        offset: u64,
        length: u64,
    },
}

pub(super) struct Release {
    pub package: Package,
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
            package: Package::Tar,
            url: linux("amd64"),
            archive: "5edbd023e837b88cc376b547ac0c8408091930ba61cb941e5b429da1e22a19ac".into(),
            compatible: vec![],
            binary: "302dffb09e4e0eb955bbc43119cf75357cc2955008f6137c1d690d15ebd8a32f".into(),
        },
        ("linux", "aarch64") => Release {
            package: Package::Tar,
            url: linux("arm64"),
            archive: "8668f9a895c444e18c6df83094e290cdb920c5ae7cbc92eb4d3e12fc10d05cea".into(),
            compatible: vec![],
            binary: "cfaf772e5aeb287a3ed871efe7cdea42ef73829888110de8047df97567486535".into(),
        },
        ("macos", "x86_64" | "aarch64") => Release {
            package: Package::DiskImage {
                streams: 52_495_052..80_614_876,
                offset: 278_528,
                length: 99_585_328,
            },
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

impl Package {
    pub(super) fn extract(&self, bytes: &[u8], dir: &Path) -> Result<()> {
        match self {
            Self::Tar => extract_tar(bytes, dir),
            Self::DiskImage {
                streams,
                offset,
                length,
            } => {
                let compressed = bytes
                    .get(streams.clone())
                    .context("missing Rex disk image streams")?;
                extract_server(compressed, *offset, *length, dir)
            }
        }
    }
}

fn extract_server(compressed: &[u8], offset: u64, length: u64, dir: &Path) -> Result<()> {
    let mut reader = lzma_rust2::XzReader::new(compressed, true);
    io::copy(&mut reader.by_ref().take(offset), &mut io::sink())?;
    let mut server = fs::File::create_new(dir.join("rex"))?;
    let written = io::copy(&mut reader.take(length), &mut server)?;
    ensure!(written == length, "truncated Rex server in disk image");
    Ok(())
}

fn extract_tar(bytes: &[u8], dir: &Path) -> Result<()> {
    fs::write(dir.join("release.tar.gz"), bytes)?;
    checked_output(
        "tar",
        Command::new("tar")
            .current_dir(dir)
            .args(["-xzf", "release.tar.gz", "rex"])
            .output(),
    )?;
    Ok(())
}
