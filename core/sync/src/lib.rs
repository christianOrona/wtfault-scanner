//! `aim-sync` — the same knowledge on every device a person uses.
//!
//! Each device puts what it knows in a folder of the person's own Google
//! Drive, and takes in what the others put there. There is no server of ours
//! in between, and nothing here runs until somebody connects an account.
//!
//! * [`engine`] — what one sync does. Knows files, not Google.
//! * [`google`] — signing in, and Drive as a place to keep files.
//! * [`remote`] — what the engine needs of such a place.
//!
//! How two devices' facts are merged is not decided here. It is
//! [`aim_session::ledger`]'s, and the files are databases that
//! [`aim_session::import`] takes in.

#![warn(missing_docs)]

pub mod engine;
#[cfg(feature = "fake-google")]
pub mod fake;
pub mod google;
pub mod remote;

pub use engine::{sync_once, Options, Problem, Report};
pub use remote::{Remote, RemoteFile, SyncError};
