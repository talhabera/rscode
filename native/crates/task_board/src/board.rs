//! Which session and which logged time belong to which task.

use crate::model::{Session, Task, TimeEntry};

/// The tasks in board order, then the sessions that belong to none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub groups: Vec<Group>,
    pub unlinked: Vec<Session>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub task: Task,
    pub sessions: Vec<Session>,
    /// The minutes of every logged session of the task. Parallel sessions add up.
    pub session_minutes: u32,
}

impl Group {
    /// The one total the board shows: the sessions' time plus the time entered by hand.
    pub fn total_minutes(&self) -> u32 {
        self.session_minutes.saturating_add(self.task.manual_minutes)
    }
}

impl Board {
    /// A link in a note wins over a `ref` in a branch name. A session belongs to one task: the first that claims it.
    pub fn new(mut tasks: Vec<Task>, sessions: Vec<Session>, entries: &[TimeEntry]) -> Self {
        tasks.sort_by(|a, b| {
            let key = |task: &Task| (task.status, task.priority.clone().unwrap_or_else(|| "~".into()), task.due.clone().unwrap_or_else(|| "~".into()));
            key(a).cmp(&key(b)).then_with(|| a.title.cmp(&b.title))
        });
        let mut groups: Vec<Group> = tasks.into_iter().map(|task| Group { task, ..Group::default() }).collect();
        let mut unlinked = Vec::new();
        for session in sessions {
            let names = [session.branch.as_deref(), session.worktree.as_deref()];
            match owner(&groups, Some(&session.id), &names) {
                Some(index) => groups[index].sessions.push(session),
                None => unlinked.push(session),
            }
        }
        for entry in entries {
            if let Some(index) = owner(&groups, entry.session.as_deref(), &[entry.branch.as_deref()]) {
                groups[index].session_minutes = groups[index].session_minutes.saturating_add(entry.minutes);
            }
        }
        Self { groups, unlinked }
    }
}

fn owner(groups: &[Group], session: Option<&str>, names: &[Option<&str>]) -> Option<usize> {
    let linked = session.and_then(|id| groups.iter().position(|group| group.task.sessions.iter().any(|linked| same_session(linked, id))));
    linked.or_else(|| {
        groups.iter().position(|group| group.task.reference.as_deref().is_some_and(|reference| names.iter().flatten().any(|name| names_reference(name, reference))))
    })
}

/// The time log keeps the first eight characters of an id.
fn same_session(a: &str, b: &str) -> bool {
    const SHORTEST: usize = 8;
    a.len().min(b.len()) >= SHORTEST && (a.starts_with(b) || b.starts_with(a))
}

/// Whether `name` holds `reference` as a whole word, so `123` is not found in `fix/41234`.
fn names_reference(name: &str, reference: &str) -> bool {
    let (name, reference) = (name.to_lowercase(), reference.trim().to_lowercase());
    if reference.is_empty() {
        return false;
    }
    name.match_indices(&reference).any(|(start, found)| {
        let before = name[..start].chars().next_back();
        let after = name[start + found.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;
    use crate::model::TaskStatus;

    fn task(title: &str, reference: Option<&str>, sessions: &[&str]) -> Task {
        Task { title: title.into(), reference: reference.map(Into::into), sessions: sessions.iter().map(|&id| id.into()).collect(), ..Task::default() }
    }

    #[test]
    fn a_link_in_a_note_wins_over_a_reference_in_the_branch() {
        let session = Session { branch: Some("fix/123-login".into()), ..fixture::session("aaaaaaaa-1", "Login") };
        let board = Board::new(vec![task("By branch", Some("123"), &[]), task("By link", None, &["aaaaaaaa-1"])], vec![session], &[]);
        let owner: Vec<_> = board.groups.iter().map(|group| (group.task.title.as_str(), group.sessions.len())).collect();
        assert_eq!(owner, [("By branch", 0), ("By link", 1)]);
    }

    #[test]
    fn a_reference_matches_a_whole_word_of_the_branch_or_worktree() {
        let on = |branch: Option<&str>, worktree: Option<&str>| {
            let session = Session { branch: branch.map(Into::into), worktree: worktree.map(Into::into), ..fixture::session("aaaaaaaa-1", "S") };
            Board::new(vec![task("T", Some("123"), &[])], vec![session], &[]).unlinked.is_empty()
        };
        assert!(on(Some("fix/123-login"), None));
        assert!(on(Some("main"), Some("task-123")));
        assert!(!on(Some("fix/41234"), None));
        assert!(!on(None, None));
    }

    #[test]
    fn the_total_adds_parallel_sessions_and_manual_time() {
        let entry = |session: &str, branch: &str, minutes| TimeEntry { session: Some(session.into()), branch: Some(branch.into()), date: "2026-01-02".into(), minutes };
        let task = Task { manual_minutes: 15, ..task("T", Some("123"), &["aaaaaaaa-1111"]) };
        let entries = [entry("aaaaaaaa", "main", 60), entry("bbbbbbbb", "fix/123", 60), entry("cccccccc", "main", 500)];
        assert_eq!(Board::new(vec![task], Vec::new(), &entries).groups[0].total_minutes(), 135);
    }

    #[test]
    fn work_in_progress_comes_first_and_done_last() {
        let with = |title: &str, status| Task { status, ..task(title, None, &[]) };
        let board = Board::new(vec![with("d", TaskStatus::Done), with("n", TaskStatus::Next), with("p", TaskStatus::InProgress)], Vec::new(), &[]);
        assert_eq!(board.groups.iter().map(|group| group.task.title.as_str()).collect::<Vec<_>>(), ["p", "n", "d"]);
    }
}
