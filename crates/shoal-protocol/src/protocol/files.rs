use super::{Forwarding, Lifetime, Target};
use crate::space_names::SpaceSelector;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileMethod {
    ListFiles {
        space: SpaceSelector,
    },
    /// The bytes of the file `id` attached to a space, read on the machine
    /// that keeps its copy: answered with
    /// [`super::Body::FileBytes`] frames as the daemon reads the copy, the
    /// last [`crate::files::FileBytes::End`].
    ReadFile {
        space: SpaceSelector,
        id: i64,
    },
    /// The record of the file `id` attached to a space, to whoever may read
    /// the file, as a listing of that file alone.
    FileRecord {
        space: SpaceSelector,
        id: i64,
    },
    /// The directory, marked as Shoal's, where this machine keeps the
    /// copies a caller here fetches of the files of `space`: in its
    /// repository's directory when this machine has the repository, else
    /// in `root_dir`.
    FetchedDirectory {
        space: SpaceSelector,
    },
    AddFiles {
        space: SpaceSelector,
        /// The files by absolute path, which the daemon copies.
        files: Vec<crate::files::NewFile>,
    },
    /// Attach to `to` copies of the files of `space` that `names` and
    /// `ids` select, or all of them. The machine that keeps them answers
    /// it, and sends each to `to`'s machine.
    AddFilesFrom {
        space: SpaceSelector,
        to: SpaceSelector,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        names: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ids: Vec<i64>,
    },
    /// Attach to `space`, as `name`, the file another machine's daemon sends
    /// on the request's duplex stream once the answer's first frame asks for
    /// it, as an added file: answered once all its `bytes` have come with
    /// the file's record.
    ReceiveFile {
        space: SpaceSelector,
        name: String,
        bytes: u64,
        /// The space and record of the file it copies, which keep one copy
        /// when it comes again, as adding one path again does.
        source: shoal_ids::space_ids::SpaceId,
        record: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        attached_by: crate::files::Attacher,
    },
    /// Attach to `space`, as `name`, the file the caller sends on the
    /// request's duplex stream once the answer's first frame asks for it:
    /// answered once all its `bytes` have come with the file's record. The
    /// caller's daemon sends the request on to the space's machine.
    UploadFile {
        space: SpaceSelector,
        name: String,
        bytes: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        source: crate::files::UploadSource,
    },
    /// Delete the attached files of a space, only those `names` and `ids`
    /// select when there are any. Without a space, it deletes those of every
    /// workspace without a running agent or command and of every removed
    /// space.
    RemoveFiles {
        space: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        names: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ids: Vec<i64>,
    },
}

impl FileMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListFiles { .. } | Self::ReadFile { .. } | Self::FileRecord { .. } => true,
            Self::FetchedDirectory { .. }
            | Self::AddFiles { .. }
            | Self::AddFilesFrom { .. }
            | Self::ReceiveFile { .. }
            | Self::UploadFile { .. }
            | Self::RemoveFiles { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListFiles { .. }
            | Self::ReadFile { .. }
            | Self::FileRecord { .. }
            | Self::FetchedDirectory { .. } => true,
            Self::AddFiles { .. }
            | Self::AddFilesFrom { .. }
            | Self::ReceiveFile { .. }
            | Self::UploadFile { .. }
            | Self::RemoveFiles { .. } => false,
        }
    }
}

impl FileMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::ReadFile { .. } | Self::ReceiveFile { .. } | Self::UploadFile { .. } => {
                Lifetime::Open
            }
            Self::ListFiles { .. }
            | Self::FileRecord { .. }
            | Self::FetchedDirectory { .. }
            | Self::AddFiles { .. }
            | Self::AddFilesFrom { .. }
            | Self::RemoveFiles { .. } => Lifetime::Reply,
        }
    }

    /// Attaching reads the files where the caller runs, which uploads them to
    /// a space elsewhere, and fetched copies are kept there; the rest read or
    /// delete the space's records, or read a copy's bytes as its machine
    /// reads them. Adding another space's files goes to the machine that
    /// keeps them, which sends them on. An upload's bytes go to the machine
    /// of the space that takes them.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ListFiles { .. }
            | Self::FileRecord { .. }
            | Self::AddFilesFrom { .. }
            | Self::RemoveFiles { .. } => Forwarding::Online,
            Self::ReadFile { .. } => Forwarding::Streamed,
            Self::ReceiveFile { .. } | Self::UploadFile { .. } => Forwarding::Duplex,
            Self::AddFiles { .. } | Self::FetchedDirectory { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ListFiles { space }
            | Self::ReadFile { space, .. }
            | Self::FileRecord { space, .. }
            | Self::AddFilesFrom { space, .. }
            | Self::RemoveFiles {
                space: Some(space), ..
            } => Some(Target::Files(space)),
            Self::ReceiveFile { space, .. } | Self::UploadFile { space, .. } => {
                Some(Target::Space(space))
            }
            // Where this machine keeps what a caller here fetches, and the
            // files a caller here attaches, which this machine sends to a
            // space elsewhere itself.
            Self::RemoveFiles { space: None, .. }
            | Self::FetchedDirectory { .. }
            | Self::AddFiles { .. } => None,
        }
    }
}
