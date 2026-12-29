//! The rows the board draws: a header per task and a card per session. Their texts are made once per change of the
//! board, not per frame.

use std::collections::HashMap;
use std::path::PathBuf;

use ::task_board::{Board, Group, Session, SessionState, TaskStatus};
use gpui::SharedString;

use crate::nls::localize_args;

/// What a row stands for, the same across refreshes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum RowKey {
    /// The note of a task, `None` for the sessions without one.
    Group(Option<PathBuf>),
    /// The id of a session.
    Card(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    Group(GroupRow),
    Card(CardRow),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct GroupRow {
    pub note: Option<PathBuf>,
    pub title: SharedString,
    pub status: Option<SharedString>,
    /// The reference, the priority, the due date and the project.
    pub details: SharedString,
    pub time: Option<SharedString>,
    pub collapsed: bool,
    pub sessions: usize,
    pub blocked: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct CardRow {
    pub id: String,
    pub name: SharedString,
    pub state: SessionState,
    /// The branch, else the worktree, else the folder.
    pub place: SharedString,
    pub in_worktree: bool,
    /// How long ago the session last changed.
    pub activity: Option<SharedString>,
}

impl Row {
    pub fn key(&self) -> RowKey {
        match self {
            Row::Group(group) => RowKey::Group(group.note.clone()),
            Row::Card(card) => RowKey::Card(card.id.clone()),
        }
    }
}

/// The board from top to bottom. `toggled` has the groups the user opened or closed; a done task starts closed.
pub(super) fn rows(board: &Board, toggled: &HashMap<Option<PathBuf>, bool>, now_ms: u64) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut add = |header: GroupRow, sessions: &[Session]| {
        let collapsed = header.collapsed;
        rows.push(Row::Group(header));
        if !collapsed {
            rows.extend(sessions.iter().map(|session| Row::Card(card(session, now_ms))));
        }
    };
    let closed = |note: &Option<PathBuf>, default| toggled.get(note).copied().unwrap_or(default);
    for group in &board.groups {
        let note = Some(group.task.path.clone());
        let collapsed = closed(&note, group.task.status == TaskStatus::Done);
        add(header(group, note, collapsed), &group.sessions);
    }
    if !board.unlinked.is_empty() {
        let unlinked = GroupRow {
            note: None,
            title: localize_args("rscode/workbench/taskBoard#unlinked", "Sessions Without a Task", &[]).into(),
            status: None,
            details: SharedString::default(),
            time: None,
            collapsed: closed(&None, false),
            sessions: board.unlinked.len(),
            blocked: blocked(&board.unlinked),
        };
        add(unlinked, &board.unlinked);
    }
    rows
}

fn header(group: &Group, note: Option<PathBuf>, collapsed: bool) -> GroupRow {
    let task = &group.task;
    let due = task.due.as_ref().map(|due| localize_args("rscode/workbench/taskBoard#due", "Due {0}", &[due]));
    let details: Vec<&str> = [&task.reference, &task.priority, &due, &task.project].into_iter().filter_map(Option::as_deref).collect();
    GroupRow {
        note,
        title: task.title.clone().into(),
        status: Some(status_label(task.status).into()),
        details: details.join("  ·  ").into(),
        time: duration_label(group.total_minutes()),
        collapsed,
        sessions: group.sessions.len(),
        blocked: blocked(&group.sessions),
    }
}

pub(super) fn blocked(sessions: &[Session]) -> usize {
    sessions.iter().filter(|session| session.state == SessionState::Blocked).count()
}

pub(super) fn card(session: &Session, now_ms: u64) -> CardRow {
    let folder = || session.cwd.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    CardRow {
        id: session.id.clone(),
        name: session.name.clone().into(),
        state: session.state.clone(),
        place: session.branch.clone().or_else(|| session.worktree.clone()).unwrap_or_else(folder).into(),
        in_worktree: session.worktree.is_some(),
        activity: session.updated_at.or(session.started_at).map(|at| crate::timeline::from_now_ago(at as i64, now_ms as i64).into()),
    }
}

pub(super) fn status_label(status: TaskStatus) -> String {
    match status {
        TaskStatus::InProgress => localize_args("rscode/workbench/taskBoard#inProgress", "In Progress", &[]),
        TaskStatus::Today => localize_args("rscode/workbench/taskBoard#today", "Today", &[]),
        TaskStatus::Waiting => localize_args("rscode/workbench/taskBoard#waiting", "Waiting", &[]),
        TaskStatus::Next => localize_args("rscode/workbench/taskBoard#next", "Next", &[]),
        TaskStatus::Inbox => localize_args("rscode/workbench/taskBoard#inbox", "Inbox", &[]),
        TaskStatus::Done => localize_args("rscode/workbench/taskBoard#done", "Done", &[]),
    }
}

/// How a state shows: its icon and its word differ too, so no one has to tell colors apart.
pub(super) struct StateLook {
    pub icon: &'static str,
    pub color: &'static str,
    pub label: SharedString,
}

pub(super) fn state_look(state: &SessionState) -> StateLook {
    let (icon, color, label) = match state {
        SessionState::Busy => ("sync", "charts.blue", localize_args("rscode/workbench/taskBoard#busy", "Working", &[])),
        SessionState::Idle => ("circle-large", "descriptionForeground", localize_args("rscode/workbench/taskBoard#idle", "Idle", &[])),
        SessionState::Blocked => ("bell-dot", "charts.yellow", localize_args("rscode/workbench/taskBoard#blocked", "Waiting for You", &[])),
        SessionState::Other(state) => ("question", "descriptionForeground", state.clone()),
    };
    StateLook { icon, color, label: label.into() }
}

/// `2h 5m`, none for no time.
pub(super) fn duration_label(minutes: u32) -> Option<SharedString> {
    let label = match (minutes / 60, minutes % 60) {
        (0, 0) => return None,
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    };
    Some(label.into())
}
