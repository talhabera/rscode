//! The model of the task board (docs/task-board.md), a feature of this fork with no upstream counterpart: tasks kept as
//! Markdown notes, the Claude Code sessions of the open folder, and the time spent on each task. No UI and no GPUI here.
//! Every function that reads the disk or runs a process blocks: call it on the background executor.

#![forbid(unsafe_code)]

pub mod board;
pub mod fixture;
pub mod model;
pub mod sessions;
pub mod store;
pub mod time;

use std::io;
use std::path::PathBuf;

pub use board::{Board, Group};
pub use model::{Session, SessionState, Task, TaskStatus, TimeEntry};

/// Where the board reads from. The app fills it from the `taskBoard.*` settings and the open folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// `taskBoard.folder`: one Markdown note per task. `None` shows sessions only.
    pub task_folder: Option<PathBuf>,
    /// `taskBoard.timeLogFolder`: one Markdown note per finished session with its minutes.
    pub time_log_folder: Option<PathBuf>,
    /// `taskBoard.claudePath`: the Claude Code executable.
    pub claude: String,
    /// The folder open in the window. Sessions in it and in its Git worktrees are shown.
    pub folder: Option<PathBuf>,
}

/// A loaded board and what could not be read. One failing source does not hide the others.
#[derive(Debug, Default)]
pub struct Loaded {
    pub board: Board,
    pub errors: Vec<(Source, io::Error)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Tasks,
    Sessions,
    TimeLog,
}

/// Reads every source and groups the sessions by task. Blocks.
pub fn load(config: &Config) -> Loaded {
    let mut errors = Vec::new();
    let tasks = read(config.task_folder.as_deref().map(store::load), Source::Tasks, &mut errors);
    let sessions = read(config.folder.as_deref().map(|folder| sessions::list(&config.claude, folder)), Source::Sessions, &mut errors);
    let entries = read(config.time_log_folder.as_deref().map(time::load), Source::TimeLog, &mut errors);
    Loaded { board: Board::new(tasks, sessions, &entries), errors }
}

fn read<T>(result: Option<io::Result<Vec<T>>>, source: Source, errors: &mut Vec<(Source, io::Error)>) -> Vec<T> {
    result.unwrap_or_else(|| Ok(Vec::new())).unwrap_or_else(|error| {
        errors.push((source, error));
        Vec::new()
    })
}
