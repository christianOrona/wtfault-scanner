//! What a sync needs of the place the files are kept.

use async_trait::async_trait;
use std::collections::BTreeMap;

/// Why a sync could not go on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// Access is gone, and only the person can give it again.
    #[error("Google no longer accepts this sign-in. Connect again.")]
    SignedOut,
    /// Nothing answered.
    #[error("Could not reach Google: {0}")]
    Offline(String),
    /// Google asked for less, or had trouble of its own. It passes.
    #[error("Google is busy just now. It will be tried again later.")]
    TryLater,
    /// The account has no room.
    #[error("The Google account is out of storage space.")]
    Full,
    /// Anything else Google said no to, in its words.
    #[error("Google refused: {0}")]
    Refused(String),
    /// Something on this device.
    #[error("{0}")]
    Local(String),
}

impl From<aim_types::AimError> for SyncError {
    fn from(e: aim_types::AimError) -> Self {
        SyncError::Local(e.message)
    }
}

/// A file in the folder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemoteFile {
    /// The place's own id for it.
    pub id: String,
    /// Its name, which says what is in it.
    pub name: String,
    /// Changes whenever its content does.
    pub revision: String,
    /// Its size in bytes, as stored.
    pub size: u64,
    /// Notes kept with it.
    pub notes: BTreeMap<String, String>,
}

/// Somewhere to keep files that every device of one person can reach.
#[async_trait]
pub trait Remote: Send + Sync {
    /// Every file of this app's in the folder.
    async fn list(&self) -> Result<Vec<RemoteFile>, SyncError>;

    /// The content of one.
    async fn download(&self, file: &RemoteFile) -> Result<Vec<u8>, SyncError>;

    /// Put a file there, over `replacing` when it is given.
    async fn upload(
        &self,
        name: &str,
        notes: &BTreeMap<String, String>,
        content: Vec<u8>,
        replacing: Option<&RemoteFile>,
    ) -> Result<RemoteFile, SyncError>;

    /// Take a file away, where the person can still get it back.
    async fn discard(&self, file: &RemoteFile) -> Result<(), SyncError>;
}
