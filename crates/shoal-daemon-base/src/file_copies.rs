use shoal_ids::space_ids::SpaceId;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use shoal_forge_types::items::attach::Attachment;

pub struct Copies {
    pub attachments: Vec<Attachment>,
    pub created: Option<PathBuf>,
}

pub fn keep_copies(
    root: &Path,
    owner: &SpaceId,
    body: &str,
    attachments: &[Attachment],
) -> Result<Copies> {
    let directory = root.join(content_key(owner, body, attachments)?);
    let mut created = None;
    if !directory.exists() {
        let staging = root.join(format!(".copying-{}", uuid::Uuid::new_v4()));
        let copied = copy_attachments(&staging, attachments)
            .and_then(|()| std::fs::rename(&staging, &directory).map_err(Into::into));
        if let Err(error) = copied {
            std::fs::remove_dir_all(&staging).ok();
            ensure!(
                directory.exists(),
                "keep {}: {error:#}",
                directory.display()
            );
        } else {
            created = Some(directory.clone());
        }
    }
    Ok(Copies {
        attachments: attachments
            .iter()
            .enumerate()
            .map(|(index, attachment)| Attachment {
                path: copy_path(&directory, index, attachment),
                alt: attachment.alt.clone(),
            })
            .collect(),
        created,
    })
}

pub fn incomplete_copies(
    root: &Path,
    owner: &SpaceId,
    body: &str,
    attachments: &[Attachment],
) -> Result<Option<PathBuf>> {
    let directory = root.join(content_key(owner, body, attachments)?);
    let complete = attachments
        .iter()
        .enumerate()
        .all(|(index, attachment)| copy_path(&directory, index, attachment).exists());
    Ok((directory.exists() && !complete).then_some(directory))
}

fn content_key(owner: &SpaceId, body: &str, attachments: &[Attachment]) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in [owner.as_str(), body] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    for attachment in attachments {
        hasher.update(attachment.path.as_os_str().as_encoded_bytes());
        hasher.update([0]);
        hasher.update(attachment.alt.as_deref().unwrap_or_default().as_bytes());
        hasher.update([0]);
        let contents = std::fs::read(&attachment.path)
            .with_context(|| format!("read {}", attachment.path.display()))?;
        hasher.update(Sha256::digest(&contents));
    }
    Ok(hex::encode(&hasher.finalize()[..16]))
}

fn copy_path(directory: &Path, index: usize, attachment: &Attachment) -> PathBuf {
    let name = attachment.path.file_name().unwrap_or_default();
    directory.join(index.to_string()).join(name)
}

fn copy_attachments(directory: &Path, attachments: &[Attachment]) -> Result<()> {
    for (index, attachment) in attachments.iter().enumerate() {
        let target = copy_path(directory, index, attachment);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        std::fs::copy(&attachment.path, &target)
            .with_context(|| format!("copy {}", attachment.path.display()))?;
    }
    Ok(())
}
