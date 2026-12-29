//! Made-up sessions, a temporary Git repository with a linked worktree, and shell scripts that stand in for `claude`.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::{Source, ancestors, focus_url, focus_url_in, list, process_ancestors};
use crate::model::{Session, SessionState};

/// A temporary folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("task-board-sessions-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// An executable shell script. A shell writes it: a file this process holds open for writing cannot be run while
    /// another test's fork has a copy of the descriptor (`ETXTBSY` on Linux).
    fn script(&self, body: &str) -> String {
        let path = self.0.join("claude");
        let written = Command::new("/bin/sh").args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$0\" && chmod +x \"$0\""]).arg(&path).arg(body).status().unwrap();
        assert!(written.success());
        path.to_str().unwrap().into()
    }

    /// A stand-in for `claude` that prints `json`, and only for `agents --json`.
    fn claude(&self, json: &str) -> String {
        fs::write(self.0.join("agents.json"), json).unwrap();
        self.script("[ \"$*\" = 'agents --json' ] && cat \"$(dirname \"$0\")/agents.json\"")
    }

    /// The repository `shop` on `main` with the linked worktree `trees/shop-12-api` on `feat/shop-12-api`.
    fn repository(&self) -> (PathBuf, PathBuf) {
        let (main, linked) = (self.dir("shop"), self.0.join("trees/shop-12-api"));
        git(&main, &["init", "--quiet", "--initial-branch=main"]);
        git(&main, &["commit", "--quiet", "--allow-empty", "--message=start"]);
        git(&main, &["worktree", "add", "--quiet", "-b", "feat/shop-12-api", linked.to_str().unwrap()]);
        (main, linked)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(folder: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn row(id: &str, cwd: &Path, rest: &str) -> String {
    format!(r#"{{"sessionId":"{id}","cwd":{:?},"name":"Name {id}"{rest}}}"#, cwd.to_str().unwrap())
}

/// The sessions `claude` reports, without the real `~/.claude`.
fn read(claude: &str, folder: &Path) -> std::io::Result<Vec<Session>> {
    Source { claude, live: None, timeout: Duration::from_secs(20) }.sessions(folder)
}

/// The state of a session with these fields.
fn state(fields: &str) -> SessionState {
    let temp = Folder::new();
    let folder = temp.dir("plain");
    let claude = temp.claude(&format!("[{}]", row("a", &folder, fields)));
    read(&claude, &folder).unwrap().remove(0).state
}

#[test]
fn finds_a_session_in_a_linked_worktree_with_its_branch() {
    let temp = Folder::new();
    let (main, linked) = temp.repository();
    let inside = linked.join("src");
    fs::create_dir_all(&inside).unwrap();
    let claude = temp.claude(&format!("[{}]", row("a", &inside, r#","kind":"interactive","pid":4242,"status":"busy","startedAt":1767225600000"#)));
    let expected = Session {
        id: "a".into(),
        name: "Name a".into(),
        cwd: inside,
        worktree: Some("shop-12-api".into()),
        branch: Some("feat/shop-12-api".into()),
        state: SessionState::Busy,
        pid: Some(4242),
        background: false,
        started_at: Some(1_767_225_600_000),
        updated_at: None,
    };
    assert_eq!(read(&claude, &main).unwrap(), [expected]);
}

#[test]
fn a_session_in_the_main_checkout_has_a_branch_and_no_worktree() {
    let temp = Folder::new();
    let (main, linked) = temp.repository();
    let claude = temp.claude(&format!("[{}]", row("a", &main, "")));
    // Also when the open folder is the linked worktree.
    for open in [&main, &linked] {
        let sessions = read(&claude, open).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!((sessions[0].worktree.as_deref(), sessions[0].branch.as_deref()), (None, Some("main")));
    }
}

#[test]
fn a_worktree_inside_the_main_checkout_wins_over_it() {
    let temp = Folder::new();
    let (main, _) = temp.repository();
    let nested = main.join(".trees/search");
    git(&main, &["worktree", "add", "--quiet", "--detach", nested.to_str().unwrap()]);
    let claude = temp.claude(&format!("[{}]", row("a", &nested, "")));
    let sessions = read(&claude, &main).unwrap();
    assert_eq!((sessions[0].worktree.as_deref(), sessions[0].branch.as_deref()), (Some("search"), None));
}

#[test]
fn leaves_out_a_session_in_another_folder() {
    let temp = Folder::new();
    let (main, _) = temp.repository();
    // `shop-old` starts with the name of the open folder and is not in it.
    let rows = [row("a", &main, ""), row("b", &temp.dir("shop-old"), ""), row("c", &temp.0, "")];
    let claude = temp.claude(&format!("[{}]", rows.join(",")));
    let ids: Vec<String> = read(&claude, &main).unwrap().into_iter().map(|session| session.id).collect();
    assert_eq!(ids, ["a"]);
}

#[test]
fn lists_a_folder_without_a_repository() {
    let temp = Folder::new();
    let folder = temp.dir("plain");
    let claude = temp.claude(&format!("[{}]", row("a", &folder.join("removed"), "")));
    let sessions = read(&claude, &folder).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!((&sessions[0].worktree, &sessions[0].branch), (&None, &None));
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_and_its_target_are_one_folder() {
    let temp = Folder::new();
    let (main, linked) = temp.repository();
    let link = temp.0.join("link");
    std::os::unix::fs::symlink(&linked, &link).unwrap();
    let claude = temp.claude(&format!("[{}]", row("a", &link, "")));
    assert_eq!(read(&claude, &main).unwrap()[0].worktree.as_deref(), Some("shop-12-api"));
}

#[test]
fn letter_case_does_not_matter_where_the_disk_ignores_it() {
    let temp = Folder::new();
    let (main, _) = temp.repository();
    let other = temp.0.join("SHOP");
    if !other.exists() {
        return; // A case-sensitive disk: two names are two folders.
    }
    let claude = temp.claude(&format!("[{}]", row("a", &other, "")));
    assert_eq!(read(&claude, &main).unwrap()[0].branch.as_deref(), Some("main"));
}

#[test]
fn reads_every_documented_state() {
    assert_eq!(state(r#","status":"busy""#), SessionState::Busy);
    assert_eq!(state(r#","status":"idle""#), SessionState::Idle);
    assert_eq!(state(r#","status":"waiting","waitingFor":"permission prompt""#), SessionState::Blocked);
    assert_eq!(state(r#","state":"blocked""#), SessionState::Blocked);
    assert_eq!(state(r#","state":"done","status":"idle""#), SessionState::Idle);
    // Between two steps of its own work the process is idle and the session is not.
    assert_eq!(state(r#","state":"working","status":"idle""#), SessionState::Busy);
    assert_eq!(state(r#","state":"working","status":"waiting""#), SessionState::Blocked);
}

#[test]
fn an_unknown_state_is_kept_as_reported() {
    assert_eq!(state(r#","state":"failed""#), SessionState::Other("failed".into()));
    assert_eq!(state(r#","status":"dreaming""#), SessionState::Other("dreaming".into()));
    assert_eq!(state(""), SessionState::Other("unknown".into()));
}

#[test]
fn every_field_is_optional() {
    let temp = Folder::new();
    let folder = temp.dir("plain");
    let cwd = folder.to_str().unwrap();
    // Without a folder or an id a row cannot be placed or linked. A wrong type counts as missing.
    let claude = temp.claude(&format!(r#"[7, {{}}, {{"sessionId":"x"}}, {{"cwd":{cwd:?}}}, {{"id":"short","cwd":{cwd:?},"kind":"background","pid":"no"}}]"#));
    let sessions = read(&claude, &folder).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!((sessions[0].id.as_str(), sessions[0].name.as_str(), sessions[0].pid, sessions[0].background), ("short", "short", None, true));
}

#[test]
fn the_live_file_fills_only_what_the_command_lacks() {
    let temp = Folder::new();
    let (folder, live) = (temp.dir("plain"), temp.dir("live"));
    fs::write(live.join("11.json"), r#"{"sessionId":"a","name":"From the file","status":"busy","startedAt":5,"updatedAt":90,"statusUpdatedAt":70,"promptedAt":80}"#).unwrap();
    // The process id was used again by another session.
    fs::write(live.join("12.json"), r#"{"sessionId":"other","updatedAt":90}"#).unwrap();
    fs::write(live.join("13.json"), "not JSON").unwrap();
    let cwd = folder.to_str().unwrap();
    let rows = [
        format!(r#"{{"sessionId":"a","cwd":{cwd:?},"pid":11}}"#),
        row("a", &folder, r#","pid":11,"status":"idle","startedAt":1"#),
        row("b", &folder, r#","pid":12,"status":"idle""#),
        row("c", &folder, r#","pid":13,"status":"idle""#),
        row("d", &folder, r#","pid":14,"status":"idle""#),
    ];
    let claude = temp.claude(&format!("[{}]", rows.join(",")));
    let sessions = Source { claude: &claude, live: Some(live), timeout: Duration::from_secs(20) }.sessions(&folder).unwrap();
    let seen: Vec<_> = sessions.iter().map(|session| (session.name.as_str(), session.state.clone(), session.started_at, session.updated_at)).collect();
    let expected = [
        ("From the file", SessionState::Busy, Some(5), Some(80)),
        ("Name a", SessionState::Idle, Some(1), Some(80)),
        ("Name b", SessionState::Idle, None, None),
        ("Name c", SessionState::Idle, None, None),
        ("Name d", SessionState::Idle, None, None),
    ];
    assert_eq!(seen, expected);
}

#[test]
fn a_missing_executable_is_an_error() {
    let temp = Folder::new();
    let missing = temp.0.join("no-claude");
    assert_eq!(list(missing.to_str().unwrap(), &temp.0).unwrap_err().kind(), ErrorKind::NotFound);
    assert!(list("", &temp.0).is_err());
}

#[test]
fn bad_output_is_an_error() {
    let temp = Folder::new();
    for output in ["", "not JSON", r#"{"sessions":[]}"#] {
        let claude = temp.claude(output);
        assert_eq!(read(&claude, &temp.0).unwrap_err().kind(), ErrorKind::InvalidData, "{output:?}");
    }
}

#[test]
fn a_failing_command_is_an_error() {
    let temp = Folder::new();
    let claude = temp.script("echo '[]'; exit 3");
    assert!(read(&claude, &temp.0).unwrap_err().to_string().contains('3'));
}

#[test]
fn output_larger_than_a_pipe_is_read_whole() {
    let temp = Folder::new();
    let folder = temp.dir("plain");
    let rows: Vec<String> = (0..2000).map(|index| row(&index.to_string(), &folder, r#","status":"idle""#)).collect();
    let claude = temp.claude(&format!("[{}]", rows.join(",")));
    assert_eq!(read(&claude, &folder).unwrap().len(), 2000);
}

#[test]
fn a_hanging_command_ends_at_the_time_limit() {
    let temp = Folder::new();
    // The first hangs with its output open, in a child that outlives it. The second closes its output and stays.
    for body in ["sleep 8; echo '[]'", "echo '[]'; exec sleep 8 >&-"] {
        let claude = temp.script(body);
        let start = Instant::now();
        let error = Source { claude: &claude, live: None, timeout: Duration::from_millis(300) }.sessions(&temp.0).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut, "{body}");
        assert!(start.elapsed() < Duration::from_secs(4), "{body}");
    }
}

#[test]
fn walks_from_a_process_to_the_first_one() {
    let table = "    1     0\n   20     1\n  300    20\n 4000   300\n  301    20\n";
    assert_eq!(ancestors(table, 4000), [4000, 300, 20, 1]);
    assert_eq!(ancestors(table, 1), [1]);
    assert!(ancestors(table, 5).is_empty());
    // Two reads of a changing table can give a loop.
    assert_eq!(ancestors("7 8\n8 7\n", 7), [7, 8]);
}

#[cfg(unix)]
#[test]
fn finds_the_parents_of_a_real_process() {
    let own = std::process::id();
    let mut child = Command::new("/bin/sleep").arg("8").spawn().unwrap();
    let found = process_ancestors(child.id());
    child.kill().unwrap();
    child.wait().unwrap();
    let found = found.unwrap();
    assert_eq!(found[..2], [child.id(), own]);
    assert!(found.contains(&std::os::unix::process::parent_id()));
}

const FOCUS_URL: &str = "warp://session/0123456789abcdef0123456789abcdef";

#[test]
fn takes_only_a_well_formed_focus_url() {
    let found = |text: &str| focus_url_in(text);
    assert_eq!(found(&format!("claude HOME=/work WARP_FOCUS_URL={FOCUS_URL} TERM=xterm")).as_deref(), Some(FOCUS_URL));
    assert_eq!(found("claude HOME=/work"), None);
    // The arguments come before the environment, and a prompt can hold any text.
    let fake = "WARP_FOCUS_URL=warp://session/ffffffffffffffffffffffffffffffff";
    assert_eq!(found(&format!("claude -p {fake} HOME=/work WARP_FOCUS_URL={FOCUS_URL}")).as_deref(), Some(FOCUS_URL));
    // The app opens the URL, so nothing else may pass.
    for url in ["file:///work/run.command", "https://session/0123456789abcdef0123456789abcdef", "warp://action/new_tab?path=/work", "warp://session/0123", "warp://session/0123456789abcdef0123456789abcdeg", ""] {
        assert_eq!(found(&format!("claude WARP_FOCUS_URL={url}")), None, "{url}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn reads_the_focus_url_of_a_real_process() {
    // The system hides the environment of its own programs such as `sleep`, so the test runs itself as the other process.
    if std::env::var_os("TASK_BOARD_TEST_WAIT").is_some() {
        std::thread::sleep(Duration::from_secs(8));
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "sessions::tests::reads_the_focus_url_of_a_real_process"])
        .env("TASK_BOARD_TEST_WAIT", "1")
        .env("WARP_FOCUS_URL", FOCUS_URL)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let found = focus_url(child.id());
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(found.unwrap().as_deref(), Some(FOCUS_URL));
    assert_eq!(focus_url(child.id()).unwrap(), None, "the process has ended");
}
