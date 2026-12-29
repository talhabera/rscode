//! Task notes on disk. Lane `task-store` (docs/task-board.md).

mod frontmatter;

use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::{fs, io};

use crate::model::{Task, TaskStatus};
use frontmatter::{Frontmatter, Token, Value};

/// Every `type: task` note of `folder`. A note that cannot be parsed is left out, never changed.
pub fn load(folder: &Path) -> io::Result<Vec<Task>> {
    let mut tasks: Vec<Task> = fs::read_dir(folder)?.filter_map(|entry| read_task(&entry.ok()?.path())).collect();
    tasks.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(tasks)
}

fn read_task(path: &Path) -> Option<Task> {
    let is_note = path.extension()?.eq_ignore_ascii_case("md") && !path.file_name()?.to_string_lossy().starts_with('.');
    // Opening a pipe would wait for its writer.
    if !is_note || !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let note = task_frontmatter(&fs::read_to_string(path).ok()?)?;
    let text = |key: &str| note.scalar(key).map(|value| value.strip_prefix("[[").and_then(|link| link.strip_suffix("]]")).unwrap_or(value).to_string());
    Some(Task {
        path: path.into(),
        title: path.file_stem()?.to_string_lossy().into_owned(),
        status: note.scalar("status").and_then(TaskStatus::from_id).unwrap_or_default(),
        reference: text("ref"),
        project: text("project"),
        area: text("area"),
        priority: text("priority"),
        due: text("due"),
        sessions: sessions(&note),
        manual_minutes: note.scalar("manualMinutes").and_then(|minutes| minutes.parse().ok()).unwrap_or_default(),
    })
}

/// The frontmatter of a task note, `None` for any other note and for one whose `status` or `sessions` has a shape the
/// board could not write back.
fn task_frontmatter(note: &str) -> Option<Frontmatter> {
    let note = Frontmatter::parse(note)?;
    let value = |key| note.entry(key).map(|entry| &entry.value);
    let readable = note.scalar("type") == Some("task")
        && matches!(value("status"), None | Some(Value::Empty | Value::Scalar(_)))
        && !matches!(value("sessions"), Some(Value::Other));
    readable.then_some(note)
}

fn sessions(note: &Frontmatter) -> Vec<String> {
    let items = match note.entry("sessions").map(|entry| &entry.value) {
        Some(Value::Scalar(item)) => std::slice::from_ref(item),
        Some(Value::Flow { items, .. } | Value::Block(items)) => items,
        _ => &[],
    };
    items.iter().filter(|item| !item.text.is_empty()).map(|item| item.text.clone()).collect()
}

/// Adds `session` to the note's `sessions`. Every other byte of the note stays.
pub fn link_session(note: &Path, session: &str) -> io::Result<()> {
    let plain = session.starts_with(|c: char| c.is_ascii_alphanumeric()) && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !plain {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a session id"));
    }
    update(note, |note, frontmatter| with_session(note, frontmatter, session))
}

/// The note with `session` linked, `None` when it already is.
fn with_session(note: &str, frontmatter: &Frontmatter, session: &str) -> Option<String> {
    if sessions(frontmatter).iter().any(|linked| same_session(linked, session)) {
        return None;
    }
    let newline = frontmatter.newline;
    let Some(entry) = frontmatter.entry("sessions") else {
        return Some(spliced(note, frontmatter.end..frontmatter.end, &format!("sessions:{newline}  - {session}{newline}")));
    };
    let next_line = |at: usize| note[at..].find('\n').map_or(note.len(), |end| at + end + 1);
    let (at, added) = match &entry.value {
        Value::Scalar(item) if item.text.is_empty() => (item.span.clone(), format!("[{session}]")),
        Value::Scalar(item) => (item.span.clone(), format!("[{}, {}]", as_list_item(&note[item.span.clone()]), quoted_like(note, item, session))),
        Value::Flow { open, items } => match items.last() {
            Some(last) => (last.span.end..last.span.end, format!(", {}", quoted_like(note, last, session))),
            None => (*open..*open, session.into()),
        },
        Value::Block(items) => {
            let last = items.last()?;
            let line = note[..last.span.start].rfind('\n').map_or(0, |end| end + 1);
            let dash = &note[line..last.span.start];
            let space = if dash.ends_with('-') { " " } else { "" };
            let at = next_line(last.span.end);
            (at..at, format!("{dash}{space}{}{newline}", quoted_like(note, last, session)))
        }
        Value::Empty | Value::Other => {
            let at = next_line(entry.colon);
            (at..at, format!("  - {session}{newline}"))
        }
    };
    Some(spliced(note, at, &added))
}

/// Removes `session` from the note's `sessions`. Every other byte of the note stays.
pub fn unlink_session(note: &Path, session: &str) -> io::Result<()> {
    update(note, |note, _| without_session(note, session))
}

/// The note without any link to `session`, `None` when it has none.
fn without_session(note: &str, session: &str) -> Option<String> {
    let mut edited = spliced(note, linked_range(note, session)?, "");
    while let Some(range) = linked_range(&edited, session) {
        edited = spliced(&edited, range, "");
    }
    Some(edited)
}

/// What to cut from the note to remove the first item that names `session`.
fn linked_range(note: &str, session: &str) -> Option<Range<usize>> {
    let frontmatter = task_frontmatter(note)?;
    let find = |items: &[Token]| items.iter().position(|item| same_session(&item.text, session));
    match &frontmatter.entry("sessions")?.value {
        Value::Scalar(item) => same_session(&item.text, session).then(|| item.span.clone()),
        Value::Block(items) => {
            let span = &items[find(items)?].span;
            Some(note[..span.start].rfind('\n')? + 1..span.end + note[span.end..].find('\n')? + 1)
        }
        Value::Flow { items, .. } => {
            let index = find(items)?;
            let span = items[index].span.clone();
            let blank = |c| c == ' ' || c == '\t';
            if let Some(rest) = note[span.end..].trim_start_matches(blank).strip_prefix(',') {
                return Some(span.start..note.len() - rest.trim_start_matches(blank).len());
            }
            // The last item takes the comma before it along, unless a comment stands between them.
            let before = index.checked_sub(1).map(|previous| items[previous].span.end);
            Some(before.filter(|&end| note[end..span.start].trim() == ",").unwrap_or(span.start)..span.end)
        }
        Value::Empty | Value::Other => None,
    }
}

/// Sets the note's `status`. Every other byte of the note stays.
pub fn set_status(note: &Path, status: TaskStatus) -> io::Result<()> {
    update(note, |note, frontmatter| with_status(note, frontmatter, status))
}

/// The note with `status`, `None` when it already has it.
fn with_status(note: &str, frontmatter: &Frontmatter, status: TaskStatus) -> Option<String> {
    let id = status.id();
    let Some(entry) = frontmatter.entry("status") else {
        return Some(spliced(note, frontmatter.end..frontmatter.end, &format!("status: {id}{}", frontmatter.newline)));
    };
    match &entry.value {
        Value::Scalar(value) if TaskStatus::from_id(&value.text) == Some(status) => None,
        Value::Scalar(value) => Some(spliced(note, value.span.clone(), &quoted_like(note, value, id))),
        _ => Some(spliced(note, entry.colon..entry.colon, &format!(" {id}"))),
    }
}

/// The board's rule for a linked session (`board.rs`): the time log keeps the first eight characters of an id.
fn same_session(a: &str, b: &str) -> bool {
    const SHORTEST: usize = 8;
    a == b || (a.len().min(b.len()) >= SHORTEST && (a.starts_with(b) || b.starts_with(a)))
}

fn spliced(note: &str, range: Range<usize>, text: &str) -> String {
    [&note[..range.start], text, &note[range.end..]].concat()
}

/// `text` in the quotes that `like` has in the note.
fn quoted_like(note: &str, like: &Token, text: &str) -> String {
    let quote = note[like.span.clone()].chars().next().filter(|c| matches!(c, '"' | '\'')).map(String::from).unwrap_or_default();
    format!("{quote}{text}{quote}")
}

/// A lone value as written, in quotes when a list would read its commas and brackets as its own.
fn as_list_item(value: &str) -> String {
    let splits = !value.starts_with(['"', '\'']) && value.contains([',', '[', ']', '{', '}']);
    if splits { format!("'{}'", value.replace('\'', "''")) } else { value.into() }
}

/// Replaces the note with what `edit` makes of it, `None` for no change. Other programs edit the notes too: when the
/// note changed since it was read, the edit starts over from the new text.
fn update(note: &Path, mut edit: impl FnMut(&str, &Frontmatter) -> Option<String>) -> io::Result<()> {
    const ATTEMPTS: usize = 5;
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let broken = || io::Error::new(io::ErrorKind::InvalidData, "not a task note the board can read");
    // A rename over a symbolic link would replace the link.
    let note = fs::canonicalize(note)?;
    for _ in 0..ATTEMPTS {
        let text = fs::read_to_string(&note)?;
        let Some(edited) = edit(&text, &task_frontmatter(&text).ok_or_else(broken)?) else { return Ok(()) };
        task_frontmatter(&edited).ok_or_else(broken)?;
        if replace(&note, &text, &edited)? {
            return Ok(());
        }
    }
    Err(io::Error::new(io::ErrorKind::ResourceBusy, "the note keeps changing"))
}

/// Renames a file with `edited` over `note`. `false` when the note no longer holds `text`.
fn replace(note: &Path, text: &str, edited: &str) -> io::Result<bool> {
    let permissions = fs::metadata(note)?.permissions();
    if permissions.readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // Hidden and without `.md`, so that no note app takes it for a note.
    let temporary = note.with_file_name(format!(".task-board-{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(edited.as_bytes())?;
        file.set_permissions(permissions)?;
        file.sync_all()?;
        if fs::read(note)? != text.as_bytes() {
            return Ok(false);
        }
        fs::rename(&temporary, note).map(|()| true)
    })();
    if !matches!(written, Ok(true)) {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests;
