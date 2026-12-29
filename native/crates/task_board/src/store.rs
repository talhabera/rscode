//! Task notes on disk. Lane `task-store` (docs/task-board.md).

use std::io;
use std::path::Path;

use crate::model::{Task, TaskStatus};

/// Every `type: task` note of `folder`. A note that cannot be parsed is left out, never changed.
pub fn load(_folder: &Path) -> io::Result<Vec<Task>> {
    Ok(Vec::new())
}

/// Adds `session` to the note's `sessions`. Every other byte of the note stays.
pub fn link_session(_note: &Path, _session: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Removes `session` from the note's `sessions`. Every other byte of the note stays.
pub fn unlink_session(_note: &Path, _session: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Sets the note's `status`. Every other byte of the note stays.
pub fn set_status(_note: &Path, _status: TaskStatus) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
