//! The time log. Lane `task-time` (docs/task-board.md).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use crate::model::TimeEntry;

/// What the last load of each folder read, by file name.
static CACHE: Mutex<BTreeMap<PathBuf, BTreeMap<OsString, Note>>> = Mutex::new(BTreeMap::new());

/// A note as it was when it was read. The file is opened again when its size or modification time is another one.
struct Note {
    size: u64,
    modified: SystemTime,
    /// `None` for a note that is not a log note or is broken.
    entry: Option<TimeEntry>,
}

/// Every `type: log` note of `folder`, by file name. Reads only, and not in subfolders. A note that cannot be read or
/// has no complete frontmatter is left out. A note that did not change since the last load is not opened.
pub fn load(folder: &Path) -> io::Result<Vec<TimeEntry>> {
    refresh(folder, read_note)
}

fn refresh(folder: &Path, mut read: impl FnMut(&Path) -> io::Result<Option<TimeEntry>>) -> io::Result<Vec<TimeEntry>> {
    let files = fs::read_dir(folder)?;
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut known = cache.remove(folder).unwrap_or_default();
    // Only the files that are still there move over, so a deleted note is forgotten.
    let mut notes = BTreeMap::new();
    for file in files {
        let path = file?.path();
        if path.extension().is_none_or(|extension| extension != "md") {
            continue;
        }
        // Taken before the read: a write in between gives another time on the next load.
        let Ok(metadata) = fs::metadata(&path) else { continue };
        let (Some(name), Ok(modified), true) = (path.file_name(), metadata.modified(), metadata.is_file()) else { continue };
        let size = metadata.len();
        let note = match known.remove(name) {
            Some(note) if note.size == size && note.modified == modified => note,
            _ => match read(&path) {
                Ok(entry) => Note { size, modified, entry },
                Err(_) => continue,
            },
        };
        notes.insert(name.to_owned(), note);
    }
    let entries = notes.values().filter_map(|note| note.entry.clone()).collect();
    cache.insert(folder.to_owned(), notes);
    Ok(entries)
}

/// The note's entry, `None` when it is not a log note. Stops at the end of the frontmatter.
fn read_note(path: &Path) -> io::Result<Option<TimeEntry>> {
    /// More than a frontmatter needs and less than a large note costs.
    const BUFFER: usize = 1024;
    /// Where the search for the closing `---` gives up.
    const LONGEST: u64 = 64 * 1024;
    let mut reader = BufReader::with_capacity(BUFFER, File::open(path)?.take(LONGEST));
    let mut line = Vec::new();
    let mut next = || -> io::Result<Option<String>> {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        Ok((read > 0).then(|| String::from_utf8_lossy(&line).trim_end().to_owned()))
    };
    if next()?.is_none_or(|first| first.trim_start_matches('\u{feff}') != "---") {
        return Ok(None);
    }
    let mut entry = TimeEntry::default();
    let mut is_log = false;
    while let Some(line) = next()? {
        if line == "---" {
            return Ok(is_log.then_some(entry));
        }
        // An indented line belongs to the key above it, and its own key has the indent in its name.
        let Some((key, text)) = line.split_once(':') else { continue };
        match key {
            "type" => is_log = value(text).as_deref() == Some("log"),
            "date" => entry.date = value(text).unwrap_or_default(),
            "minutes" => entry.minutes = value(text).and_then(|minutes| minutes.parse().ok()).unwrap_or_default(),
            "branch" => entry.branch = value(text),
            "session" => entry.session = value(text),
            _ => {}
        }
    }
    Ok(None)
}

/// A one-line YAML value without its quotes and its comment, `None` when it is empty or null.
fn value(text: &str) -> Option<String> {
    let text = text.trim();
    let quoted = ['"', '\''].into_iter().find_map(|quote| text.strip_prefix(quote)?.split_once(quote));
    let value = match quoted {
        Some((inside, _)) => inside,
        None if text.starts_with('#') => "",
        None => match text.split_once(" #").map_or(text, |(before, _)| before).trim_end() {
            "null" | "~" => "",
            plain => plain,
        },
    };
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    /// A folder of made-up notes, removed at the end of the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!("task-board-time-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, text).unwrap();
            path
        }

        fn minutes(&self) -> Vec<u32> {
            load(&self.0).unwrap().iter().map(|entry| entry.minutes).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    fn note(minutes: u32) -> String {
        format!(
            "---\ntype: log\ndate: 2026-01-02\nstart: \"09:00\"\nminutes: {minutes}\narea: Work\nproject: \"[[Shop]]\"\nkind:\nrepo: shop\nbranch: feat/shop-12-api\n\
             files: 3\ncommits: 1\nsession: 11111111\nsource: auto\nconfirmed: false\nredacted: false\n---\n\n# Checkout API\n\nminutes: 999\n"
        )
    }

    #[test]
    fn a_log_note_becomes_an_entry_even_when_it_is_not_confirmed() {
        let folder = Folder::new();
        folder.write("a.md", note(95));
        let entry = TimeEntry { session: Some("11111111".into()), branch: Some("feat/shop-12-api".into()), date: "2026-01-02".into(), minutes: 95 };
        assert_eq!(load(&folder.0).unwrap(), [entry]);
    }

    #[test]
    fn empty_and_missing_values_are_none_and_zero() {
        let folder = Folder::new();
        folder.write("empty.md", "---\ntype: log\ndate:\nminutes:\nbranch: \"\"\nsession: null\n---\n");
        folder.write("missing.md", "---\ntype: log\n---\n");
        folder.write("word.md", "---\ntype: log\nminutes: soon\n---\n");
        assert_eq!(load(&folder.0).unwrap(), vec![TimeEntry::default(); 3]);
    }

    #[test]
    fn quotes_comments_and_windows_line_endings_are_not_part_of_a_value() {
        let folder = Folder::new();
        folder.write("a.md", "\u{feff}---\r\ntype: 'log' # one session\r\nminutes: \"20\"\r\nbranch: fix/a#1 # merged\r\nsession: \"a # b\"\r\n---\r\n");
        let entry = TimeEntry { session: Some("a # b".into()), branch: Some("fix/a#1".into()), date: String::new(), minutes: 20 };
        assert_eq!(load(&folder.0).unwrap(), [entry]);
    }

    #[test]
    fn other_types_and_other_files_are_skipped() {
        let folder = Folder::new();
        folder.write("log.md", note(10));
        folder.write("task.md", note(20).replace("type: log", "type: task"));
        folder.write("nested.md", note(30).replace("type: log", "about:\n  type: log"));
        folder.write("log.txt", note(40));
        fs::create_dir(folder.0.join("folder.md")).unwrap();
        assert_eq!(folder.minutes(), [10]);
    }

    #[test]
    fn a_broken_note_does_not_hide_the_others() {
        let folder = Folder::new();
        folder.write("empty.md", "");
        folder.write("no-end.md", "---\ntype: log\nminutes: 20\n");
        folder.write("no-start.md", "type: log\nminutes: 30\n---\n");
        folder.write("not-text.md", b"---\ntype: log\nminutes: 5\nproject: \xff\xfe\n---\n");
        folder.write("ok.md", note(10));
        assert_eq!(folder.minutes(), [5, 10]);
    }

    #[test]
    fn a_frontmatter_longer_than_one_read_is_read_to_its_end() {
        let folder = Folder::new();
        for padding in 900..1100 {
            folder.write(&format!("{padding}.md"), format!("---\ntype: log\nproject: {}\nminutes: 7\n---\nbody", "é".repeat(padding)));
        }
        assert_eq!(folder.minutes(), [7; 200]);
    }

    #[test]
    fn a_changed_note_is_read_again() {
        let folder = Folder::new();
        let path = folder.write("a.md", note(10));
        assert_eq!(folder.minutes(), [10]);
        folder.write("a.md", note(100));
        assert_eq!(folder.minutes(), [100]);
        // The same size, so only the modification time tells.
        let modified = fs::metadata(&path).unwrap().modified().unwrap() + Duration::from_secs(2);
        folder.write("a.md", note(200));
        fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
        assert_eq!(folder.minutes(), [200]);
    }

    #[test]
    fn a_deleted_note_leaves_the_totals() {
        let folder = Folder::new();
        folder.write("a.md", note(10));
        let path = folder.write("b.md", note(20));
        assert_eq!(folder.minutes(), [10, 20]);
        fs::remove_file(path).unwrap();
        assert_eq!(folder.minutes(), [10]);
    }

    #[test]
    fn an_unchanged_note_is_not_opened_again() {
        let folder = Folder::new();
        folder.write("a.md", note(10));
        folder.write("b.md", note(20));
        folder.write("task.md", note(30).replace("type: log", "type: task"));
        folder.write("broken.md", "---\ntype: log\n");
        let load = || {
            let mut opened = Vec::new();
            let entries = refresh(&folder.0, |path| {
                opened.push(path.file_name().unwrap().to_str().unwrap().to_owned());
                read_note(path)
            });
            opened.sort();
            (entries.unwrap().iter().map(|entry| entry.minutes).sum::<u32>(), opened)
        };
        assert_eq!(load(), (30, ["a.md", "b.md", "broken.md", "task.md"].map(String::from).to_vec()));
        assert_eq!(load(), (30, vec![]));
        folder.write("b.md", note(200));
        assert_eq!(load(), (210, vec!["b.md".into()]));
    }

    #[test]
    fn a_note_that_could_not_be_read_is_tried_again() {
        let folder = Folder::new();
        folder.write("a.md", note(10));
        assert_eq!(refresh(&folder.0, |_| Err(io::ErrorKind::PermissionDenied.into())).unwrap(), []);
        assert_eq!(folder.minutes(), [10]);
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let folder = Folder::new();
        assert_eq!(load(&folder.0.join("none")).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    /// `cargo test --release -p task_board -- --ignored --nocapture load_time`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn load_time_of_1000_notes() {
        let folder = Folder::new();
        for index in 0..1000 {
            folder.write(&format!("{index:04}.md"), note(index) + &"A line of the note's text.\n".repeat(100));
        }
        for load_number in 1..=5 {
            let start = Instant::now();
            let entries = load(&folder.0).unwrap();
            println!("load {load_number}: {} entries in {:?}", entries.len(), start.elapsed());
        }
    }
}
