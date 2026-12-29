use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

const ID: &str = "33333333-4444-5555-6666-777777777777";

/// A folder of made-up notes, removed when the test ends.
struct Notes(PathBuf);

impl Notes {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!("task-board-store-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn add(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn titles(&self) -> Vec<String> {
        load(&self.0).unwrap().into_iter().map(|task| task.title).collect()
    }

    fn files(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load_one(content: &str) -> Option<Task> {
    let notes = Notes::new();
    notes.add("Note.md", content);
    load(&notes.0).unwrap().pop()
}

fn sessions_of(yaml: &str) -> Vec<String> {
    load_one(&format!("---\ntype: task\n{yaml}\n---\n")).expect(yaml).sessions
}

#[test]
fn a_note_becomes_a_task() {
    let notes = Notes::new();
    let path = notes.add(
        "Ödeme sayfası v2.md",
        "---\ntype: task                # other types are skipped\nstatus: in-progress\npriority: P1\ndue: 2026-01-09\nproject: \"[[Shop]]\"       # a link\narea: Work\nref: SHOP-12\neffort: 3\npackage: '@shop/web'\nsource: https://example.com/a#b\ntags: [a, b]\nsessions:                 # linked\n  - 11111111-2222\n  - \"22222222-3333\"   # by hand\nmanualMinutes: 30\n---\nstatus: done\n",
    );
    let expected = Task {
        path,
        title: "Ödeme sayfası v2".into(),
        status: TaskStatus::InProgress,
        reference: Some("SHOP-12".into()),
        project: Some("Shop".into()),
        area: Some("Work".into()),
        priority: Some("P1".into()),
        due: Some("2026-01-09".into()),
        sessions: vec!["11111111-2222".into(), "22222222-3333".into()],
        manual_minutes: 30,
    };
    assert_eq!(load(&notes.0).unwrap(), [expected]);
}

#[test]
fn absent_empty_and_unknown_values_fall_back_to_the_defaults() {
    for yaml in ["", "status:\narea:\nsessions:\nmanualMinutes:\n", "status: someday\narea: ~\nsessions: []\nmanualMinutes: soon\n", "area: ''\nsessions: null\n"] {
        let task = load_one(&format!("---\ntype: task\n{yaml}---\n")).expect(yaml);
        assert_eq!(task, Task { path: task.path.clone(), title: "Note".into(), ..Task::default() }, "{yaml}");
    }
}

#[test]
fn scalars_lose_quotes_comments_and_link_brackets() {
    for (yaml, area) in [
        ("Work # not this", "Work"),
        ("a#b", "a#b"),
        ("'it''s'", "it's"),
        ("'# kept' # not this", "# kept"),
        (r#""say \"hi\" \u0131""#, "say \"hi\" ı"),
        ("[[Shop]]", "Shop"),
        ("'[[Shop]]'", "Shop"),
        ("two words  ", "two words"),
    ] {
        let task = load_one(&format!("---\ntype: task\narea: {yaml}\n---\n")).expect(yaml);
        assert_eq!(task.area.as_deref(), Some(area), "{yaml}");
    }
}

#[test]
fn sessions_are_read_in_every_list_style() {
    for yaml in [
        "sessions: [a-1, b-2]",
        "sessions: [ 'a-1' , \"b-2\", ] # two",
        "sessions: [\n    a-1, # one\n    b-2\n  ]",
        "sessions:\n  [\n    a-1,\n    b-2,\n  ]",
        "sessions: [\n  a-1,\n  b-2\n]",
        "sessions:\n  - a-1\n  - b-2",
        "sessions:\n- a-1 # one\n\n# between\n- 'b-2'",
    ] {
        assert_eq!(sessions_of(yaml), ["a-1", "b-2"], "{yaml}");
    }
    assert_eq!(sessions_of("sessions: a-1"), ["a-1"]);
}

#[test]
fn values_the_board_does_not_know_do_not_hide_the_task() {
    let yaml = "nested:\n  status: done\n  deep:\n    - a: b\ntext: |\n  status: done\n  # not a comment\nfolded: words\n  that go on\nmap: {a: b}\nmatrix: [[a], [b]]\n\"quoted key\": 1\n# status: done\nstatus: next";
    assert_eq!(load_one(&format!("---\ntype: task\n{yaml}\n---\n")).unwrap().status, TaskStatus::Next);
}

#[test]
fn a_note_with_crlf_a_byte_order_mark_and_no_final_newline_loads() {
    let task = load_one("\u{feff}---\r\ntype: task\r\nstatus: today\r\nsessions:\r\n  - a-1\r\n---").unwrap();
    assert_eq!((task.status, task.sessions), (TaskStatus::Today, vec!["a-1".to_string()]));
}

/// No frontmatter, or frontmatter that YAML or the board cannot read.
const BROKEN: &[&str] = &[
    "",
    "Just text\n",
    "\n---\ntype: task\n---\n",
    "---\ntype: task\nstatus: next\n",
    "---\ntype: task\nno colon here\n---\n",
    "---\ntype: task\nstatus: next\nstatus: done\n---\n",
    "---\ntype: task\narea: \"open\n---\n",
    "---\ntype: task\narea: 'a' b\n---\n",
    "---\ntype: task\narea: a: b\n---\n",
    "---\ntype: task\nsessions: [a-1\n---\n",
    "---\ntype: task\nsessions: [a-1] b\n---\n",
    "---\n- type: task\n---\n",
    "---\n  type: task\n---\n",
    "---\ntype: task\nsessions:\n  first: a-1\n---\n",
    "---\ntype: task\nsessions:\n  - a-1\n  b-2\n---\n",
    "---\ntype: task\nstatus: [next]\n---\n",
    "---\ntype: task\nsessions: [first: a-1]\n---\n",
    "---\ntype: task\nsessions: [a-1, first: ]\n---\n",
    "---\ntype: task\nsessions: [a-1, - ]\n---\n",
    "---\ntype: task\nstatus:\n  [[next]]\n---\n",
    "---\ntype: task\n--- area: Work\n---\n",
];

#[test]
fn a_note_that_cannot_be_parsed_is_skipped() {
    for content in BROKEN {
        assert_eq!(load_one(content), None, "{content}");
    }
}

#[test]
fn only_markdown_notes_of_type_task_load() {
    let notes = Notes::new();
    let task = "---\ntype: task\n---\n";
    notes.add("b.md", task);
    notes.add("a.MD", task);
    notes.add("log.md", "---\ntype: log\n---\n");
    notes.add("untyped.md", "---\nstatus: next\n---\n");
    notes.add("task.txt", task);
    notes.add(".hidden.md", task);
    assert_eq!(notes.titles(), ["a", "b"]);
}

#[test]
fn an_unreadable_note_does_not_fail_the_folder() {
    let notes = Notes::new();
    notes.add("Good.md", "---\ntype: task\n---\n");
    notes.add("Bytes.md", b"---\ntype: task\n---\n\xff\xfe");
    fs::create_dir(notes.0.join("Folder.md")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(notes.0.join("nowhere"), notes.0.join("Dangling.md")).unwrap();
    assert_eq!(notes.titles(), ["Good"]);
}

#[test]
fn a_missing_folder_is_an_error() {
    let notes = Notes::new();
    assert_eq!(load(&notes.0.join("missing")).unwrap_err().kind(), io::ErrorKind::NotFound);
}

/// The note after `edit`.
fn edited(content: &str, edit: impl Fn(&Path) -> io::Result<()>) -> String {
    let notes = Notes::new();
    let path = notes.add("Ödeme sayfası v2.md", content);
    edit(&path).expect(content);
    assert_eq!(notes.files(), 1, "a temporary file stayed");
    fs::read_to_string(&path).unwrap()
}

/// A note with everything a write must keep: unknown keys, odd spacing, comments, a body that looks like frontmatter.
fn note(yaml: &str) -> String {
    format!("---\n# mine\ntype:   task   # kept\nkind: 'x'\n{yaml}effort:  3\n\npackage: \"@shop/web\"   \ntext: |\n  status: inbox\n---\n\nstatus: inbox\nsessions: [z]\n---\n\ttail  ")
}

#[test]
fn a_status_replaces_only_its_own_value() {
    for (before, after) in [
        ("status: next\n", "status: done\n"),
        ("status:   next   # why\n", "status:   done   # why\n"),
        ("status: 'next'\n", "status: 'done'\n"),
        ("status: \"next\" # why\n", "status: \"done\" # why\n"),
        ("status:\n", "status: done\n"),
        ("status:   # why\n", "status: done   # why\n"),
        ("status: ~\n", "status: done\n"),
        ("status: someday\n", "status: done\n"),
    ] {
        assert_eq!(edited(&note(before), |path| set_status(path, TaskStatus::Done)), note(after), "{before}");
    }
}

#[test]
fn an_absent_status_goes_to_the_end_of_the_frontmatter() {
    let before = "---\ntype: task\narea: Work # kept\n---\nbody";
    assert_eq!(edited(before, |path| set_status(path, TaskStatus::InProgress)), "---\ntype: task\narea: Work # kept\nstatus: in-progress\n---\nbody");
}

#[test]
fn a_link_extends_sessions_in_the_style_of_the_note() {
    for (before, after) in [
        ("sessions:\n  - a-1\n", "sessions:\n  - a-1\n  - ID\n"),
        ("sessions: # linked\n- a-1 # one\n# after\n", "sessions: # linked\n- a-1 # one\n- ID\n# after\n"),
        ("sessions:\n    -   \"a-1\"\n", "sessions:\n    -   \"a-1\"\n    -   \"ID\"\n"),
        ("sessions: [a-1]\n", "sessions: [a-1, ID]\n"),
        ("sessions: ['a-1', 'b-2' ] # two\n", "sessions: ['a-1', 'b-2', 'ID' ] # two\n"),
        ("sessions: [\n    a-1, # one\n    b-2, # two\n  ]\n", "sessions: [\n    a-1, # one\n    b-2, ID, # two\n  ]\n"),
        ("sessions: []\n", "sessions: [ID]\n"),
        ("sessions:\n", "sessions:\n  - ID\n"),
        ("sessions:   # none yet\n", "sessions:   # none yet\n  - ID\n"),
        ("sessions:\n  -\n", "sessions:\n  -\n  - ID\n"),
        ("sessions: null # none\n", "sessions: [ID] # none\n"),
        ("sessions: a-1 # one\n", "sessions: [a-1, ID] # one\n"),
        ("sessions: a, it's\n", "sessions: ['a, it''s', ID]\n"),
    ] {
        let after = note(&after.replace("ID", ID));
        assert_eq!(edited(&note(before), |path| link_session(path, ID)), after, "{before}");
        assert!(load_one(&after).unwrap().sessions.iter().any(|id| id == ID), "{after}");
    }
}

#[test]
fn a_link_adds_an_absent_sessions_key() {
    let before = "---\ntype: task\narea: Work\n---\nbody";
    assert_eq!(edited(before, |path| link_session(path, ID)), format!("---\ntype: task\narea: Work\nsessions:\n  - {ID}\n---\nbody"));
}

#[test]
fn an_unlink_removes_only_the_session() {
    for (before, after) in [
        ("sessions:\n  - a-1 # one\n  - ID # gone\n  - b-2\n", "sessions:\n  - a-1 # one\n  - b-2\n"),
        ("sessions:\n  - ID\n", "sessions:\n"),
        ("sessions:\n- 'ID'\n# kept\n- a-1\n- ID\n", "sessions:\n# kept\n- a-1\n"),
        ("sessions: [ID, a-1]\n", "sessions: [a-1]\n"),
        ("sessions: [a-1, \"ID\", b-2] # kept\n", "sessions: [a-1, b-2] # kept\n"),
        ("sessions: [a-1, ID]\n", "sessions: [a-1]\n"),
        ("sessions: [ID]\n", "sessions: []\n"),
        ("sessions: [\n    a-1, # one\n    ID # gone\n  ]\n", "sessions: [\n    a-1, # one\n     # gone\n  ]\n"),
        ("sessions: ID # kept\n", "sessions:  # kept\n"),
        // The board takes the first eight characters of an id for the id.
        ("sessions: [33333333, a-1]\n", "sessions: [a-1]\n"),
    ] {
        let after = note(&after.replace("ID", ID));
        assert_eq!(edited(&note(&before.replace("ID", ID)), |path| unlink_session(path, ID)), after, "{before}");
        assert!(load_one(&after).is_some_and(|task| task.sessions.iter().all(|id| id == "a-1" || id == "b-2")), "{after}");
    }
}

#[test]
fn line_endings_a_byte_order_mark_and_a_missing_final_newline_survive() {
    let before = "\u{feff}---\r\ntype: task\r\nstatus: next\r\neffort: 3\r\n---\r\nbody\nmixed\r\n\r\nend";
    let linked = edited(before, |path| link_session(path, ID));
    assert_eq!(linked, format!("\u{feff}---\r\ntype: task\r\nstatus: next\r\neffort: 3\r\nsessions:\r\n  - {ID}\r\n---\r\nbody\nmixed\r\n\r\nend"));
    let twice = edited(&linked, |path| link_session(path, "a-1"));
    assert_eq!(twice, linked.replace(&format!("  - {ID}\r\n"), &format!("  - {ID}\r\n  - a-1\r\n")));
    assert_eq!(edited(&linked, |path| unlink_session(path, ID)), linked.replace(&format!("  - {ID}\r\n"), ""));
    assert_eq!(edited(before, |path| set_status(path, TaskStatus::Done)), before.replace("next", "done"));
    assert_eq!(edited("---\ntype: task\n---", |path| set_status(path, TaskStatus::Done)), "---\ntype: task\nstatus: done\n---");
}

#[test]
fn a_write_without_a_change_leaves_the_file_alone() {
    let notes = Notes::new();
    let content = note(&format!("status: next # why\nsessions: [{ID}]\n"));
    let path = notes.add("Note.md", &content);
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
    link_session(&path, ID).unwrap();
    unlink_session(&path, "99999999-0000").unwrap();
    set_status(&path, TaskStatus::Next).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), content);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), long_ago);
}

#[test]
fn a_note_that_is_no_readable_task_is_never_written() {
    let other = "---\ntype: log\nstatus: next\n---\n";
    for content in BROKEN.iter().chain([&other]) {
        let notes = Notes::new();
        let path = notes.add("Note.md", content);
        for result in [link_session(&path, ID), unlink_session(&path, "a-1"), set_status(&path, TaskStatus::Done)] {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData, "{content}");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), *content);
        assert_eq!(notes.files(), 1);
    }
}

#[test]
fn an_id_that_would_break_the_note_is_refused() {
    let notes = Notes::new();
    let path = notes.add("Note.md", note(""));
    for id in ["", "a b", "a\nstatus: done", "a, b", "- a", "#a", "'a"] {
        assert_eq!(link_session(&path, id).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{id}");
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), note(""));
}

#[test]
fn a_missing_note_is_not_created() {
    let notes = Notes::new();
    let path = notes.0.join("Gone.md");
    assert_eq!(set_status(&path, TaskStatus::Done).unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(notes.files(), 0);
}

#[test]
fn links_made_at_the_same_time_all_arrive() {
    let notes = Notes::new();
    let path = notes.add("Note.md", note(""));
    std::thread::scope(|scope| {
        for number in 0..8 {
            let path = &path;
            scope.spawn(move || link_session(path, &format!("{number}{number}{number}{number}{number}{number}{number}{number}-x")).unwrap());
        }
    });
    assert_eq!(load(&notes.0).unwrap()[0].sessions.len(), 8);
    assert_eq!(notes.files(), 1);
}

#[test]
fn a_change_made_during_a_write_is_kept() {
    let notes = Notes::new();
    let path = notes.add("Note.md", "---\ntype: task\n---\n");
    let mut edits = 0;
    update(&path, |note, _| {
        edits += 1;
        if edits == 1 {
            fs::write(&path, "---\ntype: task\n---\ntyped meanwhile\n").unwrap();
        }
        Some(note.replace("type: task\n", "type: task\nstatus: done\n"))
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "---\ntype: task\nstatus: done\n---\ntyped meanwhile\n");
    assert_eq!(notes.files(), 1);
}

#[cfg(unix)]
#[test]
fn a_write_keeps_the_mode_and_a_symbolic_link() {
    use std::os::unix::fs::PermissionsExt;
    let (notes, elsewhere) = (Notes::new(), Notes::new());
    let target = elsewhere.add("Real.md", "---\ntype: task\n---\n");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    let link = notes.0.join("Linked.md");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    set_status(&link, TaskStatus::Done).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&target).unwrap(), "---\ntype: task\nstatus: done\n---\n");
    assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o640);
}

#[test]
fn a_read_only_note_stays_as_it_is() {
    let notes = Notes::new();
    let path = notes.add("Note.md", note(""));
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(set_status(&path, TaskStatus::Done).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(fs::read_to_string(&path).unwrap(), note(""));
}
