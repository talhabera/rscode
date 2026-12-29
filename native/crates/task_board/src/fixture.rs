//! Made-up data for tests and for work on the board's look.

use std::path::PathBuf;

use crate::board::Board;
use crate::model::{Session, SessionState, Task, TaskStatus, TimeEntry};

pub fn session(id: &str, name: &str) -> Session {
    Session {
        id: id.into(),
        name: name.into(),
        cwd: PathBuf::from("/work/shop"),
        worktree: None,
        branch: Some("main".into()),
        state: SessionState::Idle,
        pid: Some(4242),
        background: false,
        started_at: Some(1_767_225_600_000),
        updated_at: Some(1_767_229_200_000),
    }
}

/// Every state a card can be in: a task with two worktrees, one without sessions, a finished one, a loose session.
pub fn board() -> Board {
    let task = |title: &str, status, reference: Option<&str>| Task {
        path: PathBuf::from(format!("/notes/{title}.md")),
        title: title.into(),
        status,
        reference: reference.map(Into::into),
        ..Task::default()
    };
    let tasks = vec![
        Task { priority: Some("P1".into()), due: Some("2026-01-09".into()), project: Some("Shop".into()), manual_minutes: 30, ..task("Checkout redesign", TaskStatus::InProgress, Some("SHOP-12")) },
        task("Faster search", TaskStatus::Next, Some("SHOP-31")),
        task("Update the logo", TaskStatus::Done, None),
    ];
    let in_worktree = |id: &str, name: &str, worktree: &str, state| Session {
        worktree: Some(worktree.into()),
        branch: Some(format!("feat/{worktree}")),
        cwd: PathBuf::from(format!("/work/shop/.claude/worktrees/{worktree}")),
        state,
        ..session(id, name)
    };
    let sessions = vec![
        in_worktree("11111111-a", "Checkout API", "shop-12-api", SessionState::Busy),
        in_worktree("22222222-b", "Checkout form", "shop-12-form", SessionState::Blocked),
        session("33333333-c", "What does this module do?"),
    ];
    let entries = [TimeEntry { session: Some("11111111".into()), branch: Some("feat/shop-12-api".into()), date: "2026-01-02".into(), minutes: 95 }];
    Board::new(tasks, sessions, &entries)
}
