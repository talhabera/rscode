//! The types every part of the board shares.

use std::path::PathBuf;

/// The `status` of a task note, in board order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskStatus {
    InProgress,
    Today,
    Waiting,
    Next,
    #[default]
    Inbox,
    Done,
}

impl TaskStatus {
    pub const ALL: [TaskStatus; 6] = [Self::InProgress, Self::Today, Self::Waiting, Self::Next, Self::Inbox, Self::Done];

    /// The value in the note's frontmatter.
    pub fn id(self) -> &'static str {
        match self {
            Self::InProgress => "in-progress",
            Self::Today => "today",
            Self::Waiting => "waiting",
            Self::Next => "next",
            Self::Inbox => "inbox",
            Self::Done => "done",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.id() == id.trim())
    }
}

/// A task: one Markdown note whose frontmatter is its state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Task {
    /// The note, which identifies the task.
    pub path: PathBuf,
    /// The file name without `.md`.
    pub title: String,
    pub status: TaskStatus,
    /// `ref`: the task's id in whatever system it came from. A session whose branch or worktree names it belongs here.
    pub reference: Option<String>,
    pub project: Option<String>,
    pub area: Option<String>,
    pub priority: Option<String>,
    /// `due`, as written (`YYYY-MM-DD`).
    pub due: Option<String>,
    /// `sessions`: the ids of the sessions linked by hand or by a skill.
    pub sessions: Vec<String>,
    /// `manualMinutes`: time spent outside Claude sessions.
    pub manual_minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    /// Claude is working.
    Busy,
    /// Claude waits for the next prompt.
    Idle,
    /// Claude waits for an answer or a permission.
    Blocked,
    /// A state this version does not know, as reported.
    Other(String),
}

/// A running Claude Code session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub cwd: PathBuf,
    /// The folder name of the linked worktree it runs in, `None` in the main checkout.
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub state: SessionState,
    /// `None` for a session without a local process.
    pub pid: Option<u32>,
    pub background: bool,
    /// Milliseconds since the Unix epoch.
    pub started_at: Option<u64>,
    /// The last state change or prompt, in milliseconds since the Unix epoch.
    pub updated_at: Option<u64>,
}

/// One note of the time log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeEntry {
    /// The session's id or the start of it.
    pub session: Option<String>,
    pub branch: Option<String>,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub minutes: u32,
}
