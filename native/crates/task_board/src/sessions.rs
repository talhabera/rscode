//! The running Claude Code sessions. Lane `task-sessions` (docs/task-board.md).

use std::io;
use std::path::Path;

use crate::model::Session;

/// The sessions in `folder` and in the worktrees of its Git repository, from `<claude> agents --json`.
pub fn list(_claude: &str, _folder: &Path) -> io::Result<Vec<Session>> {
    Ok(Vec::new())
}

/// `pid` and its parents up to the first process, for finding the terminal whose shell started a session.
pub fn process_ancestors(_pid: u32) -> io::Result<Vec<u32>> {
    Ok(Vec::new())
}
