//! The running Claude Code sessions. Lane `task-sessions` (docs/task-board.md).

use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::model::{Session, SessionState};

#[cfg(test)]
mod tests;

/// The longest wait for one command. A normal run takes well under a second.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The sessions in `folder` and in the worktrees of its Git repository, from `<claude> agents --json`.
pub fn list(claude: &str, folder: &Path) -> io::Result<Vec<Session>> {
    Source { claude, live: live_folder(), timeout: TIMEOUT }.sessions(folder)
}

/// `pid` and its parents up to the first process, for finding the terminal whose shell started a session. Empty when
/// the process has ended.
pub fn process_ancestors(pid: u32) -> io::Result<Vec<u32>> {
    let table = output(Command::new("/bin/ps").args(["-ax", "-o", "pid=,ppid="]), TIMEOUT)?;
    Ok(ancestors(&String::from_utf8_lossy(&table), pid))
}

/// The URL that brings the Warp tab of the process to the front, for a session outside the app's own terminals. `None`
/// outside Warp, when the process has ended, and on another system than macOS. A background session can have the URL of
/// the tab that launched it.
pub fn focus_url(pid: u32) -> io::Result<Option<String>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    // Prints the arguments and then the whole environment, which can hold secrets: only the URL leaves this function.
    match output(Command::new("/bin/ps").args(["-Eww", "-o", "command=", "-p", &pid.to_string()]), TIMEOUT) {
        Ok(command) => Ok(focus_url_in(&String::from_utf8_lossy(&command))),
        // `ps` ran and found no such process.
        Err(error) if error.kind() == ErrorKind::Other => Ok(None),
        Err(error) => Err(error),
    }
}

/// The last `WARP_FOCUS_URL` in the output of `ps -E`. Warp does not document the variable, and the app opens the result,
/// so only `warp<channel>://session/<32 hex digits>` counts.
fn focus_url_in(command: &str) -> Option<String> {
    let valid = |url: &&str| {
        url.split_once("://session/").is_some_and(|(scheme, id)| {
            scheme.starts_with("warp") && scheme.bytes().all(|byte| byte.is_ascii_lowercase()) && id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    };
    command.split_whitespace().rev().filter_map(|word| word.strip_prefix("WARP_FOCUS_URL=")).find(valid).map(Into::into)
}

/// Where sessions are read from.
struct Source<'a> {
    claude: &'a str,
    /// Claude Code's folder with one `<pid>.json` per live session. Its format is not documented, so it only fills what
    /// the command leaves out, and anything unexpected in it is ignored.
    live: Option<PathBuf>,
    timeout: Duration,
}

impl Source<'_> {
    fn sessions(&self, folder: &Path) -> io::Result<Vec<Session>> {
        let json = output(Command::new(self.claude).args(["agents", "--json"]), self.timeout)?;
        let rows: Vec<Value> = serde_json::from_slice(&json).map_err(|error| io::Error::new(ErrorKind::InvalidData, format!("{} agents --json: {error}", self.claude)))?;
        let folder = canonical(folder);
        let worktrees = self.worktrees(&folder);
        Ok(rows.iter().filter_map(|row| self.session(row, &folder, &worktrees)).collect())
    }

    /// The session of one row, `None` when it runs elsewhere or lacks the id or the folder.
    fn session(&self, row: &Value, folder: &Path, worktrees: &[Worktree]) -> Option<Session> {
        // A background session also has a short `id`, for `claude attach`.
        let id = text(row, "sessionId").or_else(|| text(row, "id"))?;
        let cwd = PathBuf::from(text(row, "cwd")?);
        let place = canonical(&cwd);
        // A linked worktree can be inside the main checkout: the deepest one is the session's.
        let worktree = worktrees.iter().filter(|worktree| place.starts_with(&worktree.path)).max_by_key(|worktree| worktree.path.components().count());
        if worktree.is_none() && !place.starts_with(folder) {
            return None;
        }
        let pid = number(row, "pid").and_then(|pid| u32::try_from(pid).ok());
        let live = pid.and_then(|pid| self.live(pid, &id)).unwrap_or_default();
        Some(Session {
            name: text(row, "name").or_else(|| text(&live, "name")).unwrap_or_else(|| id.clone()),
            cwd,
            worktree: worktree.filter(|worktree| worktree.linked).and_then(|worktree| worktree.path.file_name()).map(|name| name.to_string_lossy().into_owned()),
            branch: worktree.and_then(|worktree| worktree.branch.clone()),
            state: state(row).or_else(|| state(&live)).unwrap_or_else(|| SessionState::Other("unknown".into())),
            pid,
            background: text(row, "kind").as_deref() == Some("background"),
            started_at: number(row, "startedAt").or_else(|| number(&live, "startedAt")),
            // `updatedAt` also moves without a state change or a prompt.
            updated_at: number(&live, "statusUpdatedAt").max(number(&live, "promptedAt")).or_else(|| number(&live, "updatedAt")),
            id,
        })
    }

    /// The live file of `pid`, unless the file is left from another session whose process id was used again.
    fn live(&self, pid: u32, id: &str) -> Option<Value> {
        let live: Value = serde_json::from_slice(&fs::read(self.live.as_ref()?.join(format!("{pid}.json"))).ok()?).ok()?;
        (text(&live, "sessionId").as_deref() == Some(id)).then_some(live)
    }

    /// The worktrees of the repository of `folder`. None without a repository or without Git: the folder's own sessions
    /// are still listed.
    fn worktrees(&self, folder: &Path) -> Vec<Worktree> {
        let mut git = Command::new("git");
        // Set when a Git hook started the app, and stronger than `-C`.
        git.arg("-C").arg(folder).args(["worktree", "list", "--porcelain"]).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
        output(&mut git, self.timeout).map(|list| worktrees(&String::from_utf8_lossy(&list))).unwrap_or_default()
    }
}

struct Worktree {
    path: PathBuf,
    /// `None` when the head is detached.
    branch: Option<String>,
    /// Not the main checkout.
    linked: bool,
}

/// Reads `git worktree list --porcelain`: one block of lines per worktree, the main one first.
fn worktrees(list: &str) -> Vec<Worktree> {
    let mut worktrees: Vec<Worktree> = Vec::new();
    for line in list.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            worktrees.push(Worktree { path: canonical(Path::new(path)), branch: None, linked: !worktrees.is_empty() });
        } else if let (Some(branch), Some(worktree)) = (line.strip_prefix("branch "), worktrees.last_mut()) {
            worktree.branch = Some(branch.strip_prefix("refs/heads/").unwrap_or(branch).into());
        }
    }
    worktrees
}

/// `state` tells what a background session does, `status` whether the process works right now. A session that drives
/// itself is `working` while its process is `idle`, so `state` counts first, except that a waiting process needs an answer.
fn state(row: &Value) -> Option<SessionState> {
    let (state, status) = (text(row, "state"), text(row, "status"));
    if status.as_deref() == Some("waiting") {
        return Some(SessionState::Blocked);
    }
    state.or(status).map(|reported| match reported.as_str() {
        "busy" | "working" => SessionState::Busy,
        "idle" | "done" => SessionState::Idle,
        "blocked" => SessionState::Blocked,
        _ => SessionState::Other(reported),
    })
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key)?.as_str().filter(|text| !text.is_empty()).map(Into::into)
}

fn number(row: &Value, key: &str) -> Option<u64> {
    row.get(key)?.as_u64()
}

fn live_folder() -> Option<PathBuf> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    config.or_else(|| Some(std::env::home_dir()?.join(".claude"))).map(|folder| folder.join("sessions"))
}

/// `path` without symbolic links and in the letter case of the disk, so equal folders compare equal. The part that no
/// longer exists stays as written.
fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => canonical(parent).join(name),
        _ => path.into(),
    })
}

/// `pid` and its parents in a table of `pid ppid` lines.
fn ancestors(table: &str, pid: u32) -> Vec<u32> {
    let parents: Vec<(u32, u32)> = table
        .lines()
        .filter_map(|line| {
            let mut columns = line.split_whitespace().map(str::parse);
            Some((columns.next()?.ok()?, columns.next()?.ok()?))
        })
        .collect();
    let mut chain = Vec::new();
    let mut next = pid;
    while let Some((pid, parent)) = parents.iter().find(|(pid, _)| *pid == next && !chain.contains(pid)) {
        chain.push(*pid);
        next = *parent;
    }
    chain
}

/// What `command` prints. A command that cannot run, fails, or takes longer than `timeout` is an error.
fn output(command: &mut Command, timeout: Duration) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let program = command.get_program().to_owned();
    let fail = |kind, what: String| io::Error::new(kind, format!("{}: {what}", OsStr::to_string_lossy(&program)));
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|error| fail(error.kind(), error.to_string()))?;
    let (sender, receiver) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        // Not joined: a process the command left behind can hold the pipe open after the command is killed.
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = sender.send(stdout.read_to_end(&mut bytes).map(|_| bytes));
        });
    }
    let read = receiver.recv_timeout(timeout);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if read.is_ok() && Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Ok(None) => break Err(fail(ErrorKind::TimedOut, format!("no answer in {timeout:?}"))),
            Err(error) => break Err(error),
        }
    };
    if status.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = status?;
    let bytes = read.map_err(|_| fail(ErrorKind::TimedOut, format!("no end of output in {timeout:?}")))??;
    if !status.success() {
        return Err(fail(ErrorKind::Other, status.to_string()));
    }
    Ok(bytes)
}
