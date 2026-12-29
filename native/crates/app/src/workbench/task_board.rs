//! The task board (docs/task-board.md): an editor tab with a group per task and a card per Claude Code session. A
//! feature of this fork, no upstream counterpart. The model is the `task_board` crate; this file draws it.

use std::path::{Path, PathBuf};

use ::task_board::{Config, Loaded};
use gpui::{Context, Div, FocusHandle, MouseButton, Stateful, Window, div, prelude::*, px};

use super::Workbench;
use crate::commands::Outcome;
use crate::editor::TextDocument;

pub const TASK_BOARD_SCHEME: &str = "task-board";
const TASK_BOARD_PATH: &str = "board";
pub const OPEN_TASK_BOARD: &str = "workbench.action.openTaskBoard";
pub(super) const TASK_BOARD_ICON: &str = "tasklist";

pub struct TaskBoard {
    focus: FocusHandle,
    loaded: Loaded,
}

impl TaskBoard {
    pub fn new(cx: &mut gpui::App) -> Self {
        Self { focus: cx.focus_handle(), loaded: Loaded::default() }
    }
}

pub(crate) fn title() -> String {
    crate::nls::localize_args("rscode/workbench/taskBoard#title", "Task Board", &[])
}

pub(crate) fn command_title() -> String {
    crate::nls::localize_args("rscode/workbench/taskBoard#open", "Open Task Board", &[])
}

impl Workbench {
    pub(super) fn register_task_board_commands(&mut self) {
        self.commands.register(OPEN_TASK_BOARD, |workbench, _, window, cx| {
            workbench.open_task_board(window, cx);
            Outcome::done()
        });
    }

    pub(super) fn task_board_active(&self) -> bool {
        self.editors.active().is_some_and(|editor| editor.document().is(TASK_BOARD_SCHEME, Path::new(TASK_BOARD_PATH)))
    }

    /// Opens the one board tab, or activates it, and reads the board again.
    fn open_task_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = PathBuf::from(TASK_BOARD_PATH);
        self.leave_locked_group(TASK_BOARD_SCHEME, &path);
        match self.editors.editors.iter().position(|editor| editor.document().is(TASK_BOARD_SCHEME, &path)) {
            Some(index) => self.editors.activate(index),
            None => {
                let document = TextDocument::from_text(TASK_BOARD_SCHEME, &path, "", "utf8".into(), None, &self.languages, &self.settings.lock().unwrap());
                self.editors.open(document, false);
            }
        }
        self.editors_changed(cx);
        window.focus(&self.task_board.focus.clone(), cx);
        self.refresh_task_board(cx);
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

    /// Reads the board on the background executor: it runs processes and reads many files.
    fn refresh_task_board(&self, cx: &mut Context<Self>) {
        let config = self.task_board_config();
        let load = cx.background_executor().spawn(async move { ::task_board::load(&config) });
        cx.spawn(async move |workbench, cx| {
            let loaded = load.await;
            let _ = workbench.update(cx, |workbench, cx| {
                workbench.task_board.loaded = loaded;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn task_board_body(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let board = &self.task_board.loaded.board;
        let counts = crate::nls::localize_args(
            "rscode/workbench/taskBoard#counts",
            "{0} tasks, {1} sessions",
            &[&board.groups.len().to_string(), &(board.unlinked.len() + board.groups.iter().map(|group| group.sessions.len()).sum::<usize>()).to_string()],
        );
        div()
            .id("task-board")
            .debug_selector(|| "task-board".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(24.))
            .bg(self.color("editor.background"))
            .text_color(self.color("foreground"))
            .track_focus(&self.task_board.focus)
            .on_mouse_down(MouseButton::Left, cx.listener(|workbench, _, window, cx| window.focus(&workbench.task_board.focus.clone(), cx)))
            .child(div().text_size(px(20.)).child(title()))
            .child(div().text_color(self.color("descriptionForeground")).child(counts))
    }
}

/// A leading `~/` of a folder setting is the home folder.
fn expand_home(value: &str, home: Option<PathBuf>) -> PathBuf {
    match (value.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_setting_expands_the_home_folder() {
        assert_eq!(expand_home("~/notes/tasks", Some("/home/me".into())), PathBuf::from("/home/me/notes/tasks"));
        assert_eq!(expand_home("/srv/tasks", Some("/home/me".into())), PathBuf::from("/srv/tasks"));
    }

    #[gpui::test]
    fn the_command_opens_one_board_tab_and_focuses_it(cx: &mut gpui::TestAppContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let (sender, _host) = std::sync::mpsc::channel();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx));
        for _ in 0..2 {
            workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command(OPEN_TASK_BOARD, Vec::new(), window, cx)));
            cx.run_until_parked();
        }
        workbench.update_in(cx, |workbench, window, _| {
            assert!(workbench.task_board_active());
            assert!(workbench.task_board.focus.is_focused(window));
            assert_eq!(workbench.editors.all_tabs().filter(|editor| editor.document().scheme == TASK_BOARD_SCHEME).count(), 1);
        });
        assert!(cx.debug_bounds("task-board").is_some_and(|bounds| bounds.size.width > px(0.) && bounds.size.height > px(0.)));
    }
}
