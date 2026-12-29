//! The task board (docs/task-board.md): an editor tab with a group per task and a card per Claude Code session. A
//! feature of this fork, no upstream counterpart. The model is the `task_board` crate; this file has the tab's state,
//! its refresh and its actions, `task_board/view.rs` draws it.

use std::cell::Cell;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ::task_board::{Board, Config, Loaded, Session, Source, Task};
use gpui::{Bounds, Context, FocusHandle, Pixels, SharedString, UniformListScrollHandle, Window};
use serde_json::json;

use super::Workbench;
use super::context_menu::ItemRun;
use super::editor_groups::MAIN_PART;
use super::layout::Part;
use crate::commands::Outcome;
use crate::editor::{OpenEditor, TextDocument};
use crate::menus::MenuAction;
use crate::nls::localize_args;
use crate::quick_input::{Entry, Item, Kind, QuickInput};

mod activate;
mod rows;
mod view;

use rows::{Row, RowKey, rows, status_label};

pub const TASK_BOARD_SCHEME: &str = "task-board";
const TASK_BOARD_PATH: &str = "board";
pub const OPEN_TASK_BOARD: &str = "workbench.action.openTaskBoard";
pub(super) const TASK_BOARD_ICON: &str = "tasklist";
const REFRESH_INTERVAL: Duration = Duration::from_secs(3);

const LINK_ITEM: &str = "rscode.taskBoard.linkToTask";
const UNLINK_ITEM: &str = "rscode.taskBoard.unlink";

pub struct TaskBoard {
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    sources: Sources,
    /// The settings and the folder of the last read.
    config: Config,
    /// `None` until the first read ends.
    board: Option<Board>,
    /// What the last read could not get, and the line that says so.
    unread: Vec<Source>,
    errors: Option<SharedString>,
    /// The groups the user opened (`false`) or closed (`true`), by note.
    collapsed: HashMap<Option<PathBuf>, bool>,
    rows: Vec<Row>,
    /// The row the keyboard is on.
    focused: Option<RowKey>,
    /// A read runs. A request in the meantime is one more read after it, never a second one beside it.
    reading: bool,
    read_again: bool,
    /// The refresh loop runs: from the first draw until a tick finds the tab hidden.
    polling: Cell<bool>,
}

/// Where the board's data comes from and what its actions reach outside the window.
struct Sources {
    load: Arc<dyn Fn(&Config) -> Loaded + Send + Sync>,
    ancestors: Arc<dyn Fn(u32) -> io::Result<Vec<u32>> + Send + Sync>,
    focus_url: Arc<dyn Fn(u32) -> io::Result<Option<String>> + Send + Sync>,
    link: Arc<LinkWriter>,
    unlink: Arc<LinkWriter>,
    activate: Rc<dyn Fn(&[u32]) -> bool>,
}

type LinkWriter = dyn Fn(&Path, &str) -> io::Result<()> + Send + Sync;

impl Default for Sources {
    fn default() -> Self {
        Self {
            load: Arc::new(::task_board::load),
            ancestors: Arc::new(::task_board::sessions::process_ancestors),
            focus_url: Arc::new(::task_board::sessions::focus_url),
            link: Arc::new(::task_board::store::link_session),
            unlink: Arc::new(::task_board::store::unlink_session),
            activate: Rc::new(activate::activate_app),
        }
    }
}

impl TaskBoard {
    pub fn new(cx: &mut gpui::App) -> Self {
        Self {
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            sources: Sources::default(),
            config: Config::default(),
            board: None,
            unread: Vec::new(),
            errors: None,
            collapsed: HashMap::new(),
            rows: Vec::new(),
            focused: None,
            reading: false,
            read_again: false,
            polling: Cell::new(false),
        }
    }

    fn session(&self, id: &str) -> Option<&Session> {
        let board = self.board.as_ref()?;
        board.groups.iter().flat_map(|group| &group.sessions).chain(&board.unlinked).find(|session| session.id == id)
    }

    /// The notes that link `session` and the id as each has it: a note may hold the short form.
    fn links(&self, session: &Session) -> Vec<(PathBuf, String)> {
        let tasks = self.board.iter().flat_map(|board| &board.groups).map(|group| &group.task);
        tasks.flat_map(|task| task.sessions.iter().filter(|linked| links(linked, session)).map(|linked| (task.path.clone(), linked.clone()))).collect()
    }

    fn update_rows(&mut self) -> bool {
        let rows = self.board.as_ref().map(|board| rows(board, &self.collapsed, crate::terminal::now_ms())).unwrap_or_default();
        let changed = rows != self.rows;
        self.rows = rows;
        changed
    }

    fn focused_index(&self) -> Option<usize> {
        let focused = self.focused.as_ref()?;
        self.rows.iter().position(|row| row.key() == *focused)
    }
}

/// Whether the id `linked` of a note names `session`: the crate's own grouping answers, so there is one rule.
fn links(linked: &str, session: &Session) -> bool {
    let task = Task { sessions: vec![linked.to_owned()], ..Task::default() };
    Board::new(vec![task], vec![session.clone()], &[]).unlinked.is_empty()
}

pub(crate) fn title() -> String {
    localize_args("rscode/workbench/taskBoard#title", "Task Board", &[])
}

pub(crate) fn command_title() -> String {
    localize_args("rscode/workbench/taskBoard#open", "Open Task Board", &[])
}

fn is_task_board(editor: &OpenEditor) -> bool {
    editor.document().is(TASK_BOARD_SCHEME, Path::new(TASK_BOARD_PATH))
}

impl Workbench {
    pub(super) fn register_task_board_commands(&mut self) {
        self.commands.register(OPEN_TASK_BOARD, |workbench, _, window, cx| {
            workbench.open_task_board(window, cx);
            Outcome::done()
        });
    }

    pub(super) fn task_board_active(&self) -> bool {
        self.editors.active().is_some_and(is_task_board)
    }

    /// Opens the one board tab, or activates it. The tab reads the board when it draws.
    fn open_task_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = PathBuf::from(TASK_BOARD_PATH);
        self.leave_locked_group(TASK_BOARD_SCHEME, &path);
        match self.editors.editors.iter().position(is_task_board) {
            Some(index) => self.editors.activate(index),
            None => {
                let document = TextDocument::from_text(TASK_BOARD_SCHEME, &path, "", "utf8".into(), None, &self.languages, &self.settings.lock().unwrap());
                self.editors.open(document, false);
            }
        }
        self.editors_changed(cx);
        window.focus(&self.task_board.focus.clone(), cx);
        cx.notify();
    }

    fn task_board_config(&self) -> Config {
        let text = |key: &str| self.setting(key).as_str().map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
        let folder = |key: &str| text(key).map(|value| expand_home(&value, crate::home_dir()));
        Config {
            task_folder: folder("taskBoard.folder"),
            time_log_folder: folder("taskBoard.timeLogFolder"),
            claude: text("taskBoard.claudePath").unwrap_or_else(|| "claude".into()),
            folder: self.workspace().and_then(|workspace| workspace.folders.first()).and_then(|folder| folder.local_path()).map(Path::to_path_buf),
        }
    }

    /// The group whose shown tab is the board; none while another tab, a maximized group or a hidden editor part
    /// covers it.
    fn task_board_group(&self) -> Option<u32> {
        self.groups_including_modal().find(|&group| {
            self.editors.group_active_tab(group).is_some_and(is_task_board)
                && self.part_of_group(group).is_none_or(|part| {
                    let covered = self.editor_groups.part_grid(part).is_some_and(|grid| grid.is_maximized()) && self.part_active_group(part) != Some(group);
                    !covered && (part != MAIN_PART || self.is_part_visible(Part::Editor))
                })
        })
    }

    /// Keeps the board fresh from the draw that shows it until a tick finds it hidden. The next draw starts it again.
    fn poll_task_board(&self, cx: &mut Context<Self>) {
        if self.task_board.polling.replace(true) {
            return;
        }
        cx.spawn(async move |workbench, cx| {
            loop {
                let shown = workbench.update(cx, |workbench, cx| {
                    let group = workbench.task_board_group();
                    match group {
                        Some(group) => {
                            let window = workbench.group_window(group);
                            let on_screen = window.is_none_or(|window| window.update(cx, |_, window, _| crate::windows_state::is_on_screen(window)).unwrap_or(true));
                            if on_screen && !workbench.task_board.reading {
                                workbench.refresh_task_board(cx);
                            }
                        }
                        None => workbench.task_board.polling.set(false),
                    }
                    group.is_some()
                });
                if !matches!(shown, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(REFRESH_INTERVAL).await;
            }
        })
        .detach();
    }

    /// Reads the board on the background executor: it runs processes and reads many files.
    fn refresh_task_board(&mut self, cx: &mut Context<Self>) {
        if self.task_board.reading {
            self.task_board.read_again = true;
            return;
        }
        self.task_board.reading = true;
        let config = self.task_board_config();
        self.task_board.config = config.clone();
        let read = self.task_board.sources.load.clone();
        let load = cx.background_executor().spawn(async move { read(&config) });
        cx.spawn(async move |workbench, cx| {
            let loaded = load.await;
            let _ = workbench.update(cx, |workbench, cx| {
                workbench.task_board.reading = false;
                if workbench.show_loaded_board(loaded) {
                    workbench.notify_task_board(cx);
                }
                if std::mem::take(&mut workbench.task_board.read_again) {
                    workbench.refresh_task_board(cx);
                }
            });
        })
        .detach();
    }

    /// Takes a read board. False when the tab would draw the same again.
    fn show_loaded_board(&mut self, loaded: Loaded) -> bool {
        let board = &mut self.task_board;
        let errors = error_line(&loaded.errors);
        let changed = board.board.as_ref() != Some(&loaded.board) || board.errors != errors;
        board.board = Some(loaded.board);
        board.unread = loaded.errors.iter().map(|(source, _)| *source).collect();
        board.errors = errors;
        // The rows change alone when only the time since the last activity did.
        board.update_rows() || changed
    }

    /// Draws the part that shows the board again, and no other.
    fn notify_task_board(&self, cx: &mut Context<Self>) {
        match self.task_board_group().and_then(|group| self.part_of_group(group)) {
            Some(MAIN_PART) => self.notify_editor_view(cx),
            _ => cx.notify(),
        }
    }

    fn set_task_group_collapsed(&mut self, note: Option<PathBuf>, collapsed: bool, cx: &mut Context<Self>) {
        self.task_board.collapsed.insert(note, collapsed);
        self.task_board.update_rows();
        self.notify_task_board(cx);
    }

    /// A click or Enter on a row: a header opens or closes its group, a card shows its session.
    fn open_task_board_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.task_board.rows.get(index).cloned() else { return };
        self.task_board.focused = Some(row.key());
        match row {
            Row::Group(group) => self.set_task_group_collapsed(group.note, !group.collapsed, cx),
            Row::Card(card) => {
                self.notify_task_board(cx);
                self.open_session(&card.id, window, cx);
            }
        }
    }

    /// Shows the terminal that runs the session, else its Warp tab, else brings the app that runs it to the front.
    fn open_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.task_board.session(id) else { return };
        let name = session.name.clone();
        let Some(pid) = session.pid else {
            self.notify_warning(localize_args("rscode/workbench/taskBoard#noProcess", "\"{0}\" has no process on this computer to show.", &[&name]));
            return cx.notify();
        };
        let (ancestors, focus_url) = (self.task_board.sources.ancestors.clone(), self.task_board.sources.focus_url.clone());
        // Without the parents no terminal and no app matches, and without a link no tab does: the message covers both.
        let found = cx.background_executor().spawn(async move { (ancestors(pid).unwrap_or_default(), focus_url(pid).ok().flatten()) });
        // Terminals open in the main window, also from a board in an editor window.
        let clicked = window.window_handle();
        let main_window = self.auxiliary_windows.main_window.unwrap_or(clicked);
        cx.spawn(async move |workbench, cx| {
            let (pids, tab) = found.await;
            let _ = main_window.update(cx, |_, window, cx| {
                let _ = workbench.update(cx, |workbench, cx| {
                    if workbench.show_terminal_of(&pids, window, cx) {
                        if main_window != clicked {
                            window.activate_window();
                        }
                    } else if workbench.show_terminal_of_other_window(&pids, window, cx) {
                        // Shown there.
                    } else if let Some(tab) = &tab {
                        // After the terminals: an app started from a Warp tab hands the tab's link on to its own terminals.
                        cx.open_url(tab);
                    } else if !(workbench.task_board.sources.activate)(&pids) {
                        workbench.notify_warning(localize_args("rscode/workbench/taskBoard#notShown", "\"{0}\" runs outside this window, and its app could not be brought to the front.", &[&name]));
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    /// Focuses the terminal whose shell is one of `pids`.
    fn show_terminal_of(&mut self, pids: &[u32], window: &mut Window, cx: &mut Context<Self>) -> bool {
        let instances = &self.terminal_view.instances;
        let shell = pids.iter().find_map(|&pid| instances.iter().find(|instance| instance.pid.is_some_and(|shell| u32::try_from(shell) == Ok(pid))));
        let Some(id) = shell.map(|instance| instance.id) else { return false };
        self.show_extension_terminal(id, false, window, cx);
        true
    }

    /// The other windows are of this app too, so bringing the app to the front would show nothing.
    fn show_terminal_of_other_window(&self, pids: &[u32], window: &Window, cx: &mut Context<Self>) -> bool {
        let this = window.window_handle().window_id();
        let others = cx.windows().into_iter().filter(|handle| handle.window_id() != this).filter_map(|handle| handle.downcast::<Workbench>());
        others.into_iter().any(|handle| {
            let shown = handle.update(cx, |workbench, window, cx| {
                let shown = workbench.show_terminal_of(pids, window, cx);
                if shown {
                    window.activate_window();
                }
                shown
            });
            shown.unwrap_or(false)
        })
    }

    fn show_session_menu(&mut self, id: &str, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.task_board.session(id) else { return };
        let linked = !self.task_board.links(session).is_empty();
        let has_tasks = self.task_board.board.as_ref().is_some_and(|board| !board.groups.is_empty());
        self.task_board.focused = Some(RowKey::Card(id.to_owned()));
        let item = |id: &str, title: String, enabled| MenuAction::Command { id: id.into(), title, enabled, checked: false, alt: None };
        let actions = vec![
            item(LINK_ITEM, localize_args("rscode/workbench/taskBoard#link", "Link to Task...", &[]), has_tasks),
            item(UNLINK_ITEM, localize_args("rscode/workbench/taskBoard#unlink", "Unlink", &[]), linked),
        ];
        self.show_context_menu_actions(actions, &Default::default(), anchor, Vec::new(), window, cx);
        let (link, unlink) = (id.to_owned(), id.to_owned());
        if let Some(menu) = self.context_menu.as_mut() {
            menu.item_runs = HashMap::from([
                (LINK_ITEM.to_owned(), Rc::new(move |workbench: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>| workbench.pick_task_for_session(&link, window, cx)) as ItemRun),
                (UNLINK_ITEM.to_owned(), Rc::new(move |workbench: &mut Workbench, _: &mut Window, cx: &mut Context<Workbench>| workbench.unlink_session(&unlink, cx)) as ItemRun),
            ]);
        }
        self.notify_task_board(cx);
    }

    fn pick_task_for_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = &self.task_board.board else { return };
        let notes: Vec<PathBuf> = board.groups.iter().map(|group| group.task.path.clone()).collect();
        let items = board.groups.iter().enumerate().map(|(index, group)| {
            let task = &group.task;
            let status = status_label(task.status);
            let description: Vec<&str> = [Some(status.as_str()), task.reference.as_deref(), task.project.as_deref()].into_iter().flatten().collect();
            Entry::Item(Item { handle: index as i64, label: task.title.clone(), description: Some(description.join("  ·  ")), ..Item::default() })
        });
        let mut input = QuickInput::new(0, Kind::QuickPick);
        input.placeholder = Some(localize_args("rscode/workbench/taskBoard#pickTask", "Select the task this session belongs to", &[]));
        input.match_on_description = true;
        input.set_items(items.collect());
        let picked = self.choose(input, window, cx);
        let session = id.to_owned();
        cx.spawn(async move |workbench, cx| {
            let Some(index) = picked.await.ok().and_then(Result::ok).and_then(|picked| picked.as_u64()) else { return };
            let Some(note) = notes.into_iter().nth(index as usize) else { return };
            let _ = workbench.update(cx, |workbench, cx| workbench.link_session(&session, note, cx));
        })
        .detach();
    }

    /// A session belongs to one task, so a link to another one replaces the links it has.
    fn link_session(&mut self, id: &str, note: PathBuf, cx: &mut Context<Self>) {
        let Some(session) = self.task_board.session(id) else { return };
        let (kept, replaced): (Vec<_>, Vec<_>) = self.task_board.links(session).into_iter().partition(|(linked, _)| *linked == note);
        let link = kept.is_empty().then(|| (note, id.to_owned()));
        self.write_session_links(link, replaced, cx);
    }

    fn unlink_session(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(session) = self.task_board.session(id) else { return };
        let links = self.task_board.links(session);
        self.write_session_links(None, links, cx);
    }

    /// Writes the new link before the old ones go: a failure leaves a session with two links, not with none.
    fn write_session_links(&mut self, link: Option<(PathBuf, String)>, unlinks: Vec<(PathBuf, String)>, cx: &mut Context<Self>) {
        let (add, remove) = (self.task_board.sources.link.clone(), self.task_board.sources.unlink.clone());
        let write = cx.background_executor().spawn(async move {
            let named = |note: &Path, result: io::Result<()>| result.map_err(|error| (note.to_path_buf(), error));
            if let Some((note, session)) = link {
                named(&note, add(&note, &session))?;
            }
            unlinks.iter().try_for_each(|(note, session)| named(note, remove(note, session)))
        });
        cx.spawn(async move |workbench, cx| {
            let written = write.await;
            let _ = workbench.update(cx, |workbench, cx| {
                if let Err((note, error)) = written {
                    workbench.notify_error(localize_args("rscode/workbench/taskBoard#linkFailed", "Could not write the link to {0}: {1}", &[&note.to_string_lossy(), &error.to_string()]));
                    cx.notify();
                }
                workbench.refresh_task_board(cx);
            });
        })
        .detach();
    }

    fn open_task_folder_setting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        drop(self.execute_command("workbench.action.openSettings", vec![json!({ "query": "taskBoard.folder" })], window, cx));
    }
}

/// The sources that failed in one line, none when every one was read.
fn error_line(errors: &[(Source, io::Error)]) -> Option<SharedString> {
    let parts: Vec<String> = errors
        .iter()
        .map(|(source, error)| {
            let error = error.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
            match source {
                Source::Tasks => localize_args("rscode/workbench/taskBoard#tasksFailed", "Tasks not read: {0}", &[&error]),
                Source::Sessions => localize_args("rscode/workbench/taskBoard#sessionsFailed", "Sessions not read: {0}", &[&error]),
                Source::TimeLog => localize_args("rscode/workbench/taskBoard#timeFailed", "Time log not read: {0}", &[&error]),
            }
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("  ·  ").into())
}

/// A leading `~/` of a folder setting is the home folder.
fn expand_home(value: &str, home: Option<PathBuf>) -> PathBuf {
    match (value.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(value),
    }
}

#[cfg(test)]
mod tests;
