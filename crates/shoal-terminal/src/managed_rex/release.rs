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
        executable: Range<u64>,
        resources: Vec<Resource>,
    },
}

#[derive(Clone)]
pub(super) struct Resource {
    pub path: &'static str,
    pub extent: Range<u64>,
    pub hash: String,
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
                executable: 278_528..99_863_856,
                resources: vec![
                    Resource {
                        path: "Rex Server.rex/Contents/_CodeSignature/CodeResources",
                        extent: 274_432..276_880,
                        hash: "560ddc37434fab93ad1ed1486fffd41492c1a454488256790318d2ea21fac035"
                            .into(),
                    },
                    Resource {
                        path: "Rex Server.rex/Contents/Resources/App Icon.icns",
                        extent: 99_864_576..99_938_182,
                        hash: "a0407a1799bb96c9bb74b731f284f24215fcd4a9eb57cda872a4d064cc5cc2fe"
                            .into(),
                    },
                    Resource {
                        path: "Rex Server.rex/Contents/Info.plist",
                        extent: 99_938_304..99_941_567,
                        hash: "99b755106992147494a56545aa5609cf89cc73b479f7d8acc5b1eb3e7f6a0d19"
                            .into(),
                    },
                ],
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

pub(super) const MAC_PROGRAM: &str = "Rex Server.rex/Contents/MacOS/rex";

impl Package {
    pub(super) fn program(&self) -> &'static str {
        match self {
            Self::Tar => "rex",
            Self::DiskImage { .. } => MAC_PROGRAM,
        }
    }

    pub(super) fn resources(&self) -> &[Resource] {
        match self {
            Self::Tar => &[],
            Self::DiskImage { resources, .. } => resources,
        }
    }

    pub(super) fn verify_resources(&self, dir: &Path) -> Result<()> {
        for resource in self.resources() {
            let path = dir.join(resource.path);
            ensure!(
                path.symlink_metadata()?.is_file(),
                "invalid Rex resource {}",
                path.display()
            );
            verify(&fs::read(path)?, &resource.hash)?;
        }
        Ok(())
    }

    pub(super) fn extract(&self, bytes: &[u8], dir: &Path) -> Result<()> {
        match self {
            Self::Tar => extract_tar(bytes, dir),
            Self::DiskImage {
                streams,
                executable,
                resources,
            } => {
                let compressed = bytes
                    .get(streams.clone())
                    .context("missing Rex disk image streams")?;
                let mut files = vec![(self.program(), executable)];
                files.extend(resources.iter().map(|file| (file.path, &file.extent)));
                files.sort_by_key(|(_, extent)| extent.start);
                extract_files(compressed, files, dir)
            }
        }
    }
}

fn extract_files(compressed: &[u8], files: Vec<(&str, &Range<u64>)>, dir: &Path) -> Result<()> {
    let mut reader = lzma_rust2::XzReader::new(compressed, true);
    let mut position = 0;
    for (name, extent) in files {
        ensure!(
            extent.start >= position && !extent.is_empty(),
            "invalid Rex extent for {name}"
        );
        io::copy(
            &mut reader.by_ref().take(extent.start - position),
            &mut io::sink(),
        )?;
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut file = fs::File::create_new(path)?;
        let length = extent.end - extent.start;
        let written = io::copy(&mut reader.by_ref().take(length), &mut file)?;
        ensure!(written == length, "truncated Rex file {name} in disk image");
        position = extent.end;
    }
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
