//! Draws the task board: the summary and its notices, then one list of group headers and session cards.

use ::task_board::{SessionState, Source};
use gpui::{AnyElement, Bounds, ClickEvent, Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Role, ScrollStrategy, SharedString, Stateful, Window, div, prelude::*, px, uniform_list};

use super::rows::{CardRow, GroupRow, Row, RowKey, blocked, state_look};
use super::title;
use crate::nls::localize_args;
use crate::workbench::Workbench;
use crate::workbench::editor_menus::point_anchor;
use crate::workbench::hover::{HoverContent, HoverOptions};

/// Headers and cards share one height, so the list lays out only the rows in view.
const ROW_HEIGHT: f32 = 46.;
const PADDING: f32 = 24.;
/// Wider than this the state is too far from the name to read them together.
const MAX_WIDTH: f32 = 960.;
const CHEVRON: f32 = 16.;

impl Workbench {
    pub(in crate::workbench) fn task_board_body(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.poll_task_board(cx);
        let list_focused = self.task_board.focus.is_focused(window);
        let list = uniform_list(
            "task-board-rows",
            self.task_board.rows.len(),
            cx.processor(move |workbench, range: std::ops::Range<usize>, _, cx| range.map(|index| workbench.task_board_row(index, list_focused, cx)).collect::<Vec<_>>()),
        )
        .track_scroll(&self.task_board.scroll)
        .size_full();
        let handle = self.task_board.scroll.0.borrow().base_handle.clone();
        div()
            .id("task-board")
            .debug_selector(|| "task-board".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(self.color("editor.background"))
            .text_color(self.color("foreground"))
            .text_size(px(13.))
            .track_focus(&self.task_board.focus)
            .role(Role::Tree)
            .aria_label(title())
            .on_key_down(cx.listener(Self::task_board_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(|workbench, _, window, cx| window.focus(&workbench.task_board.focus.clone(), cx)))
            .child(self.task_board_header(cx))
            .child(div().relative().flex_1().min_h_0().child(list).child(self.scrollable_layer("task-board-rows", &handle, cx)))
    }

    fn task_board_header(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.task_board;
        let dim = self.color("descriptionForeground");
        let header = div().flex_none().flex().flex_col().gap(px(6.)).max_w(px(MAX_WIDTH + 2. * PADDING)).px(px(PADDING)).pt(px(20.)).pb(px(8.)).child(div().text_size(px(20.)).child(title()));
        let Some(board) = &state.board else {
            return header.child(div().text_color(dim).child(localize_args("rscode/workbench/taskBoard#loading", "Reading tasks and sessions...", &[])));
        };
        let groups = board.groups.iter().map(|group| group.sessions.as_slice()).chain([board.unlinked.as_slice()]);
        let (sessions, waiting) = groups.fold((0, 0), |(all, waiting), sessions| (all + sessions.len(), waiting + blocked(sessions)));
        let counts = localize_args("rscode/workbench/taskBoard#counts", "Tasks: {0}  ·  Sessions: {1}", &[&board.groups.len().to_string(), &sessions.to_string()]);
        let summary = div().flex().items_center().gap(px(12.)).text_color(dim).child(counts).when(waiting > 0, |line| line.child(self.task_board_waiting(waiting)));

        let no_tasks = (board.groups.is_empty() && !state.unread.contains(&Source::Tasks)).then(|| match &state.config.task_folder {
            None => div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .text_color(dim)
                .child(localize_args("rscode/workbench/taskBoard#noFolder", "Tasks are Markdown notes in a folder you choose.", &[]))
                .child(
                    div()
                        .id("task-board-set-folder")
                        .debug_selector(|| "task-board-set-folder".into())
                        .role(Role::Link)
                        .cursor_pointer()
                        .text_color(self.color("textLink.foreground"))
                        .hover(|link| link.text_color(self.color("textLink.activeForeground")).underline())
                        .on_click(cx.listener(|workbench, _, window, cx| workbench.open_task_folder_setting(window, cx)))
                        .child(localize_args("rscode/workbench/taskBoard#setFolder", "Set the Task Folder", &[])),
                ),
            Some(folder) => div().text_color(dim).child(localize_args("rscode/workbench/taskBoard#noTasks", "No task notes in {0}.", &[&folder.to_string_lossy()])),
        });
        let no_sessions = (sessions == 0 && !state.unread.contains(&Source::Sessions)).then(|| {
            let text = match state.config.folder {
                None => localize_args("rscode/workbench/taskBoard#noWorkspace", "Open a folder to see the Claude Code sessions that run in it.", &[]),
                Some(_) => localize_args("rscode/workbench/taskBoard#noSessions", "No Claude Code session runs in this folder. Start one in a terminal and it shows here.", &[]),
            };
            div().debug_selector(|| "task-board-no-sessions".into()).text_color(dim).child(text)
        });
        let errors = state.errors.clone().map(|errors| {
            div()
                .debug_selector(|| "task-board-errors".into())
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(dim)
                .child(self.icon("warning", 16., 14., dim))
                .child(one_line(errors.clone()))
                .child(self.hover_target("task-board-errors-hover", HoverContent::Text(errors.to_string()), HoverOptions::mouse()))
        });
        header.child(summary).children(no_tasks).children(no_sessions).children(errors)
    }

    /// How many sessions wait for the user, in the look of their cards.
    fn task_board_waiting(&self, waiting: usize) -> Div {
        let look = state_look(&SessionState::Blocked);
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_color(self.color("foreground"))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.icon(look.icon, 16., 14., self.color(look.color)))
            .child(localize_args("rscode/workbench/taskBoard#waitingCount", "Waiting for you: {0}", &[&waiting.to_string()]))
    }

    fn task_board_row(&self, index: usize, list_focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.task_board.rows.get(index) else { return div().into_any_element() };
        let focused = list_focused && self.task_board.focused.as_ref().is_some_and(|key| match (key, row) {
            (RowKey::Group(note), Row::Group(group)) => *note == group.note,
            (RowKey::Card(id), Row::Card(card)) => *id == card.id,
            _ => false,
        });
        let row = match row {
            Row::Group(group) => self.task_board_group_header(group, focused),
            Row::Card(card) => self.task_board_card(card, focused, cx),
        };
        let row = row
            .when(focused, |row| row.border_color(self.color("focusBorder")).aria_active_descendant())
            .cursor_pointer()
            .on_click(cx.listener(move |workbench, _: &ClickEvent, window, cx| workbench.open_task_board_row(index, window, cx)));
        div().h(px(ROW_HEIGHT)).w_full().max_w(px(MAX_WIDTH + 2. * PADDING)).px(px(PADDING)).child(row).into_any_element()
    }

    /// The task's title and state, its facts, and on the right its time. A closed group says what it hides.
    fn task_board_group_header(&self, group: &GroupRow, focused: bool) -> Stateful<Div> {
        let dim = self.color("descriptionForeground");
        let selector = match &group.note {
            Some(_) => format!("task-board-group-{}", group.title),
            None => "task-board-unlinked".into(),
        };
        let id = match &group.note {
            Some(note) => SharedString::from(format!("task-board-group-{}", note.display())),
            None => "task-board-unlinked".into(),
        };
        let pill = |text: SharedString| div().flex_none().px(px(6.)).rounded_full().border_1().border_color(self.color_or("widget.border", "contrastBorder")).text_size(px(11.)).line_height(px(16.)).text_color(dim).child(text);
        let hidden = group.collapsed && group.sessions > 0;
        div()
            .id(id)
            .debug_selector(move || selector)
            .role(Role::TreeItem)
            .aria_level(1)
            .when(group.sessions > 0, |header| header.aria_expanded(!group.collapsed))
            .aria_label(group.title.clone())
            // The gap above keeps a header with the cards under it.
            .mt(px(12.))
            .h(px(ROW_HEIGHT - 16.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(4.))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(!focused, |header| header.hover(|header| header.bg(self.color("list.hoverBackground"))))
            // An arrow with nothing under it would promise something.
            .child(match group.sessions {
                0 => div().flex_none().size(px(CHEVRON)),
                _ => self.icon(if group.collapsed { "chevron-right" } else { "chevron-down" }, CHEVRON, 16., self.color("foreground")),
            })
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_weight(FontWeight::SEMIBOLD).child(group.title.clone()))
            .children(group.status.clone().map(pill))
            .child(one_line(group.details.clone()).flex_1().text_size(px(12.)).text_color(dim))
            .when(hidden && group.blocked > 0, |header| header.child(self.task_board_waiting(group.blocked)))
            .when(hidden, |header| header.child(div().flex_none().text_size(px(12.)).text_color(dim).child(localize_args("rscode/workbench/taskBoard#sessionCount", "Sessions: {0}", &[&group.sessions.to_string()]))))
            .children(group.time.clone().map(|time| div().flex_none().pr(px(8.)).text_size(px(12.)).child(time)))
    }

    /// A session: its state as an icon and a word, its name, where it runs and when it last moved.
    fn task_board_card(&self, card: &CardRow, focused: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = state_look(&card.state);
        let waits = card.state == SessionState::Blocked;
        let dim = self.color("descriptionForeground");
        let (background, border) = match waits {
            true => (self.color("inputValidation.warningBackground"), self.color_or("inputValidation.warningBorder", "contrastBorder")),
            false => (self.color("editorWidget.background"), self.color_or("widget.border", "contrastBorder")),
        };
        let id = SharedString::from(format!("task-board-card-{}", card.id));
        let (selector, menu_id) = (id.clone(), card.id.clone());
        let label = [Some(&card.name), Some(&look.label), Some(&card.place), card.activity.as_ref()].into_iter().flatten().map(SharedString::as_ref).collect::<Vec<_>>().join(", ");
        div()
            .id(id)
            .debug_selector(move || selector.to_string())
            .role(Role::TreeItem)
            .aria_level(2)
            .aria_label(label)
            .ml(px(CHEVRON + 8.))
            .h(px(ROW_HEIGHT - 4.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(background)
            // A waiting card keeps its background under the pointer: it is what makes it stand out.
            .when(!focused, |row| row.hover(|row| row.border_color(self.color("focusBorder"))))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |workbench, event: &MouseDownEvent, window, cx| {
                    window.focus(&workbench.task_board.focus.clone(), cx);
                    workbench.show_session_menu(&menu_id, point_anchor(event.position), window, cx);
                }),
            )
            .child(self.icon(look.icon, 16., 16., self.color(look.color)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(one_line(card.name.clone()).line_height(px(18.)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(dim)
                            .child(self.icon(if card.in_worktree { "worktree" } else { "git-branch" }, 14., 12., dim))
                            .child(one_line(card.place.clone()))
                            .children(card.activity.clone().map(|activity| div().flex_none().pl(px(4.)).child(format!("·  {activity}")))),
                    ),
            )
            .child(div().flex_none().text_size(px(12.)).when(waits, |state| state.font_weight(FontWeight::SEMIBOLD)).when(!waits, |state| state.text_color(dim)).child(look.label))
    }

    /// The tree's keys: the arrows, Home and End move, Left and Right close and open a group, Enter and Space do what a
    /// click does, Shift+F10 shows the menu at the row.
    fn task_board_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        let Some(last) = self.task_board.rows.len().checked_sub(1) else { return };
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let current = self.task_board.focused_index();
        let row = current.map(|index| self.task_board.rows[index].clone());
        let target = match (event.keystroke.key.as_str(), row) {
            ("down", _) => current.map_or(0, |index| (index + 1).min(last)),
            ("up", _) => current.map_or(0, |index| index.saturating_sub(1)),
            ("home", _) => 0,
            ("end", _) => last,
            ("left", Some(Row::Group(group))) if !group.collapsed => return self.set_task_group_collapsed(group.note, true, cx),
            ("right", Some(Row::Group(group))) if group.collapsed => return self.set_task_group_collapsed(group.note, false, cx),
            ("right", Some(Row::Group(_))) => current.map_or(0, |index| (index + 1).min(last)),
            ("left", Some(Row::Card(_))) => {
                let above = &self.task_board.rows[..current.unwrap_or(0)];
                above.iter().rposition(|row| matches!(row, Row::Group(_))).unwrap_or(0)
            }
            ("enter" | "space", Some(_)) => {
                cx.stop_propagation();
                return self.open_task_board_row(current.unwrap_or(0), window, cx);
            }
            ("f10", Some(Row::Card(card))) if modifiers.shift => {
                cx.stop_propagation();
                let anchor = self.task_board_row_bounds(current.unwrap_or(0));
                return self.show_session_menu(&card.id, anchor, window, cx);
            }
            _ => return,
        };
        cx.stop_propagation();
        self.task_board.focused = Some(self.task_board.rows[target].key());
        self.task_board.scroll.scroll_to_item(target, ScrollStrategy::Nearest);
        self.notify_task_board(cx);
    }

    /// Where the list draws row `index`.
    fn task_board_row_bounds(&self, index: usize) -> Bounds<Pixels> {
        let handle = self.task_board.scroll.0.borrow().base_handle.clone();
        let mut bounds = handle.bounds();
        bounds.origin.y += handle.offset().y + px(ROW_HEIGHT * index as f32);
        bounds.origin.x += px(PADDING + CHEVRON + 8.);
        bounds.size.height = px(ROW_HEIGHT);
        bounds
    }

    /// The first of two theme colors that is set: most borders exist in high contrast themes only.
    fn color_or(&self, key: &str, fallback: &str) -> gpui::Rgba {
        self.theme.color(key).unwrap_or_else(|| self.color(fallback))
    }
}

/// Text that ends in an ellipsis where its box does.
fn one_line(text: SharedString) -> Div {
    div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(text)
}
