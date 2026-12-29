//! The time log. Lane `task-time` (docs/task-board.md).

use std::io;
use std::path::Path;

use crate::model::TimeEntry;

/// Every `type: log` note of `folder`. Reads only.
pub fn load(_folder: &Path) -> io::Result<Vec<TimeEntry>> {
    Ok(Vec::new())
}
