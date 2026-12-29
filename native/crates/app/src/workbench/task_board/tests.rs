use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ::task_board::{SessionState, fixture};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px};

use super::rows::{card, duration_label, state_look};
use super::*;

const CHECKOUT: &str = "task-board-group-Checkout redesign";
const LOGO: &str = "task-board-group-Update the logo";
const UNLINKED: &str = "task-board-unlinked";
const API_CARD: &str = "task-board-card-11111111-a";
const FORM_CARD: &str = "task-board-card-22222222-b";
const LOOSE_CARD: &str = "task-board-card-33333333-c";
const REFRESH: Duration = Duration::from_secs(3);

/// What the board asked of its sources.
#[derive(Default)]
struct Calls {
    loads: AtomicUsize,
    links: Mutex<Vec<String>>,
    activated: Mutex<Vec<Vec<u32>>>,
}

impl Calls {
    fn loads(&self) -> usize {
        self.loads.load(Ordering::SeqCst)
    }

    fn links(&self) -> Vec<String> {
        self.links.lock().unwrap().clone()
    }
}

fn window(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.add_window_view(|_, cx| new_workbench(cx))
}

fn new_workbench(cx: &mut Context<Workbench>) -> Workbench {
    let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
    let themes = exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap();
    let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
    let (sender, _host) = std::sync::mpsc::channel();
    Workbench::new(theme, app_root, None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx)
}

/// Sources that answer `load` and record every call. No session has a terminal and no app comes to the front.
fn sources(load: impl Fn() -> Loaded + Send + Sync + 'static) -> (Sources, Arc<Calls>) {
    let calls = Arc::new(Calls::default());
    let (loads, links, unlinks, activations) = (calls.clone(), calls.clone(), calls.clone(), calls.clone());
    let sources = Sources {
        load: Arc::new(move |_| {
            loads.loads.fetch_add(1, Ordering::SeqCst);
            load()
        }),
        ancestors: Arc::new(|pid| Ok(vec![pid, 1])),
        focus_url: Arc::new(|_| Ok(None)),
        link: Arc::new(move |note, session| {
            links.links.lock().unwrap().push(format!("link {} {session}", note.display()));
            Ok(())
        }),
        unlink: Arc::new(move |note, session| {
            unlinks.links.lock().unwrap().push(format!("unlink {} {session}", note.display()));
            Ok(())
        }),
        activate: Rc::new(move |pids| {
            activations.activated.lock().unwrap().push(pids.to_vec());
            false
        }),
    };
    (sources, calls)
}

fn loaded(board: Board) -> Loaded {
    Loaded { board, errors: Vec::new() }
}

fn open(sources: Sources, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (workbench, cx) = window(cx);
    workbench.update(cx, |workbench, _| workbench.task_board.sources = sources);
    run(&workbench, OPEN_TASK_BOARD, cx);
    (workbench, cx)
}

fn run(workbench: &Entity<Workbench>, command: &str, cx: &mut VisualTestContext) {
    workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command(command, Vec::new(), window, cx)));
    cx.run_until_parked();
}

fn wait(duration: Duration, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

fn click(selector: &'static str, button: MouseButton, cx: &mut VisualTestContext) {
    let position = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn")).center();
    cx.simulate_mouse_down(position, button, Modifiers::default());
    cx.simulate_mouse_up(position, button, Modifiers::default());
    cx.run_until_parked();
}

fn drawn(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn top(selector: &'static str, cx: &mut VisualTestContext) -> f32 {
    f32::from(cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn")).origin.y)
}

fn messages(workbench: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    workbench.read_with(cx, |workbench, _| workbench.notifications.model.items.iter().map(|item| item.message.raw.clone()).collect())
}

/// Runs the item titled `title` of the open context menu through its keys, or panics when it is disabled.
fn pick_menu_item(workbench: &Entity<Workbench>, title: &str, cx: &mut VisualTestContext) {
    let run = workbench.read_with(cx, |workbench, _| {
        let menu = workbench.context_menu.as_ref().expect("a context menu is open");
        let id = menu.levels[0].actions.iter().find_map(|action| match action {
            MenuAction::Command { id, title: item, enabled: true, .. } if item == title => Some(id.clone()),
            _ => None,
        });
        menu.item_runs[&id.unwrap_or_else(|| panic!("no enabled item {title}"))].clone()
    });
    workbench.update_in(cx, |workbench, window, cx| {
        workbench.hide_context_menu(window, cx);
        run(workbench, window, cx);
    });
    cx.run_until_parked();
}

/// Accepts the quick pick's item `label`.
fn pick_task(workbench: &Entity<Workbench>, label: &str, cx: &mut VisualTestContext) {
    workbench.update_in(cx, |workbench, window, cx| {
        drop(workbench.with_current_quick_input(window, cx, |input| {
            let handle = input.rows.iter().find(|row| row.item.label == label).unwrap().item.handle;
            input.set_active_items(&[handle]);
            input.accept_from_ui();
        }))
    });
    cx.run_until_parked();
}

fn item_enabled(workbench: &Entity<Workbench>, title: &str, cx: &mut VisualTestContext) -> bool {
    workbench.read_with(cx, |workbench, _| {
        let menu = workbench.context_menu.as_ref().expect("a context menu is open");
        menu.levels[0].actions.iter().any(|action| matches!(action, MenuAction::Command { title: item, enabled: true, .. } if item == title))
    })
}

#[test]
fn a_folder_setting_expands_the_home_folder() {
    assert_eq!(expand_home("~/notes/tasks", Some("/home/me".into())), PathBuf::from("/home/me/notes/tasks"));
    assert_eq!(expand_home("/srv/tasks", Some("/home/me".into())), PathBuf::from("/srv/tasks"));
}

#[gpui::test]
fn the_command_opens_one_board_tab_and_focuses_it(cx: &mut TestAppContext) {
    let (workbench, cx) = open(sources(|| loaded(Board::default())).0, cx);
    run(&workbench, OPEN_TASK_BOARD, cx);
    workbench.update_in(cx, |workbench, window, _| {
        assert!(workbench.task_board_active());
        assert!(workbench.task_board.focus.is_focused(window));
        assert_eq!(workbench.editors.all_tabs().filter(|editor| editor.document().scheme == TASK_BOARD_SCHEME).count(), 1);
    });
    assert!(cx.debug_bounds("task-board").is_some_and(|bounds| bounds.size.width > px(0.) && bounds.size.height > px(0.)));
}

#[gpui::test]
fn sessions_show_under_their_task_and_the_unlinked_ones_last(cx: &mut TestAppContext) {
    let (_, cx) = open(sources(|| loaded(fixture::board())).0, cx);
    let order = [CHECKOUT, API_CARD, FORM_CARD, "task-board-group-Faster search", LOGO, UNLINKED, LOOSE_CARD].map(|selector| top(selector, cx));
    assert!(order.is_sorted_by(|a, b| a < b), "{order:?}");
}

#[gpui::test]
fn a_click_on_a_group_hides_and_shows_its_cards(cx: &mut TestAppContext) {
    let (_, cx) = open(sources(|| loaded(fixture::board())).0, cx);
    click(CHECKOUT, MouseButton::Left, cx);
    assert!(!drawn(API_CARD, cx) && !drawn(FORM_CARD, cx));
    assert!(drawn(LOOSE_CARD, cx), "the other groups stay open");
    wait(REFRESH, cx);
    assert!(!drawn(API_CARD, cx), "a refresh keeps the group collapsed");
    click(CHECKOUT, MouseButton::Left, cx);
    assert!(drawn(API_CARD, cx) && drawn(FORM_CARD, cx));
}

#[gpui::test]
fn a_done_task_starts_collapsed(cx: &mut TestAppContext) {
    let finished = || {
        let mut board = fixture::board();
        let session = board.unlinked.pop().unwrap();
        board.groups.last_mut().unwrap().sessions.push(session);
        loaded(board)
    };
    let (_, cx) = open(sources(finished).0, cx);
    assert!(drawn(LOGO, cx) && !drawn(LOOSE_CARD, cx));
    assert!(!drawn(UNLINKED, cx), "no group without unlinked sessions");
    click(LOGO, MouseButton::Left, cx);
    assert!(drawn(LOOSE_CARD, cx));
}

#[gpui::test]
fn a_click_on_a_card_focuses_the_terminal_that_runs_it(cx: &mut TestAppContext) {
    let (mut sources, calls) = sources(|| loaded(fixture::board()));
    let shell = Arc::new(AtomicUsize::new(0));
    let parent = shell.clone();
    sources.ancestors = Arc::new(move |pid| Ok(vec![pid, parent.load(Ordering::SeqCst) as u32, 1]));
    let (workbench, cx) = open(sources, cx);
    let (first, second) = workbench.update_in(cx, |workbench, window, cx| {
        let mut create = |pid| {
            workbench.create_terminal(None, false, window, cx);
            let id = workbench.terminal_view.active_instance_id().unwrap();
            workbench.terminal_view.instance_mut(id).unwrap().pid = Some(pid);
            id
        };
        (create(5001), create(5002))
    });
    shell.store(5001, Ordering::SeqCst);
    run(&workbench, OPEN_TASK_BOARD, cx);
    assert_eq!(workbench.read_with(cx, |workbench, _| workbench.terminal_view.active_instance_id()), Some(second));

    click(FORM_CARD, MouseButton::Left, cx);
    workbench.update_in(cx, |workbench, window, _| {
        assert_eq!(workbench.terminal_view.active_instance_id(), Some(first));
        assert!(workbench.terminal_view_visible());
        assert!(workbench.terminal_view.focus.is_focused(window));
    });
    assert!(calls.activated.lock().unwrap().is_empty(), "no other app comes to the front");
}

#[gpui::test]
fn a_card_whose_terminal_is_in_another_window_focuses_it_there(cx: &mut TestAppContext) {
    let other = cx.add_window(|_, cx| new_workbench(cx));
    let id = other
        .update(cx, |workbench, window, cx| {
            workbench.create_terminal(None, false, window, cx);
            let id = workbench.terminal_view.active_instance_id().unwrap();
            workbench.terminal_view.instance_mut(id).unwrap().pid = Some(4242);
            workbench.close_terminal_view(cx);
            id
        })
        .unwrap();
    let (sources, calls) = sources(|| loaded(fixture::board()));
    let (workbench, cx) = open(sources, cx);
    click(FORM_CARD, MouseButton::Left, cx);
    other
        .update(cx, |workbench, window, _| {
            assert!(workbench.terminal_view_visible() && workbench.terminal_view.focus.is_focused(window));
            assert_eq!(workbench.terminal_view.active_instance_id(), Some(id));
        })
        .unwrap();
    assert!(calls.activated.lock().unwrap().is_empty() && messages(&workbench, cx).is_empty());
}

#[gpui::test]
fn a_card_without_a_terminal_here_brings_its_app_to_the_front_or_says_why_not(cx: &mut TestAppContext) {
    let (sources, calls) = sources(|| loaded(fixture::board()));
    let (workbench, cx) = open(sources, cx);
    click(FORM_CARD, MouseButton::Left, cx);
    assert_eq!(*calls.activated.lock().unwrap(), [vec![4242, 1]]);
    let shown = messages(&workbench, cx);
    assert!(matches!(shown.as_slice(), [message] if message.contains("Checkout form")), "{shown:?}");

    let activate = calls.clone();
    workbench.update(cx, |workbench, _| {
        workbench.task_board.sources.activate = Rc::new(move |pids| {
            activate.activated.lock().unwrap().push(pids.to_vec());
            true
        });
    });
    click(API_CARD, MouseButton::Left, cx);
    assert_eq!(calls.activated.lock().unwrap().len(), 2);
    assert_eq!(messages(&workbench, cx).len(), 1, "no message when the app came to the front");
}

#[gpui::test]
fn a_card_in_a_warp_tab_opens_that_tab(cx: &mut TestAppContext) {
    const TAB: &str = "warp://session/00000000000000000000000000000001";
    let (mut sources, calls) = sources(|| loaded(fixture::board()));
    sources.focus_url = Arc::new(|pid| Ok((pid == 4242).then(|| TAB.to_owned())));
    let (workbench, cx) = open(sources, cx);
    click(FORM_CARD, MouseButton::Left, cx);
    assert_eq!(cx.opened_url().as_deref(), Some(TAB));
    assert!(calls.activated.lock().unwrap().is_empty(), "the tab's link brings its app to the front");
    assert!(messages(&workbench, cx).is_empty());
}

#[gpui::test]
fn a_terminal_here_wins_over_a_warp_tab(cx: &mut TestAppContext) {
    let (mut sources, _) = sources(|| loaded(fixture::board()));
    // A shell started from Warp hands its variables on to an app started there, and that app to its terminals.
    sources.focus_url = Arc::new(|_| Ok(Some("warp://session/00000000000000000000000000000001".to_owned())));
    let (workbench, cx) = open(sources, cx);
    workbench.update_in(cx, |workbench, window, cx| {
        workbench.create_terminal(None, false, window, cx);
        let id = workbench.terminal_view.active_instance_id().unwrap();
        workbench.terminal_view.instance_mut(id).unwrap().pid = Some(4242);
    });
    run(&workbench, OPEN_TASK_BOARD, cx);
    click(FORM_CARD, MouseButton::Left, cx);
    assert!(workbench.update_in(cx, |workbench, window, _| workbench.terminal_view.focus.is_focused(window)));
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn link_to_task_writes_the_picked_note_and_reads_the_board_again(cx: &mut TestAppContext) {
    let (sources, calls) = sources(|| loaded(fixture::board()));
    let (workbench, cx) = open(sources, cx);
    click(LOOSE_CARD, MouseButton::Right, cx);
    assert!(!item_enabled(&workbench, "Unlink", cx), "no note links it");
    pick_menu_item(&workbench, "Link to Task...", cx);
    let labels: Vec<String> = workbench.read_with(cx, |workbench, _| {
        workbench.quick_inputs.current().unwrap().items().iter().filter_map(|entry| if let Entry::Item(item) = entry { Some(item.label.clone()) } else { None }).collect()
    });
    assert_eq!(labels, ["Checkout redesign", "Faster search", "Update the logo"]);
    let loads = calls.loads();
    pick_task(&workbench, "Faster search", cx);
    assert_eq!(calls.links(), ["link /notes/Faster search.md 33333333-c"]);
    assert_eq!(calls.loads(), loads + 1);
}

#[gpui::test]
fn linking_moves_a_session_and_unlink_removes_the_id_as_the_note_has_it(cx: &mut TestAppContext) {
    // The note holds the short id, as the time log does.
    let linked = || {
        let mut board = fixture::board();
        let session = board.unlinked.pop().unwrap();
        board.groups[1].task.sessions = vec!["99999999".into(), "33333333".into()];
        board.groups[1].sessions.push(session);
        loaded(board)
    };
    let (sources, calls) = sources(linked);
    let (workbench, cx) = open(sources, cx);
    click(LOOSE_CARD, MouseButton::Right, cx);
    pick_menu_item(&workbench, "Unlink", cx);
    assert_eq!(calls.links(), ["unlink /notes/Faster search.md 33333333"]);

    calls.links.lock().unwrap().clear();
    click(LOOSE_CARD, MouseButton::Right, cx);
    pick_menu_item(&workbench, "Link to Task...", cx);
    pick_task(&workbench, "Checkout redesign", cx);
    assert_eq!(calls.links(), ["link /notes/Checkout redesign.md 33333333-c", "unlink /notes/Faster search.md 33333333"], "the new link is written before the old one goes");
}

#[gpui::test]
fn a_link_that_cannot_be_written_is_reported(cx: &mut TestAppContext) {
    let (mut sources, _) = sources(|| loaded(fixture::board()));
    sources.link = Arc::new(|_, _| Err(std::io::Error::other("read-only folder")));
    let (workbench, cx) = open(sources, cx);
    click(LOOSE_CARD, MouseButton::Right, cx);
    pick_menu_item(&workbench, "Link to Task...", cx);
    pick_task(&workbench, "Checkout redesign", cx);
    let shown = messages(&workbench, cx);
    assert!(matches!(shown.as_slice(), [message] if message.contains("read-only folder")), "{shown:?}");
}

#[gpui::test]
fn the_board_refreshes_every_three_seconds_only_while_it_shows(cx: &mut TestAppContext) {
    let (sources, calls) = sources(|| loaded(fixture::board()));
    let (workbench, cx) = open(sources, cx);
    assert_eq!(calls.loads(), 1);
    wait(REFRESH, cx);
    wait(REFRESH, cx);
    assert_eq!(calls.loads(), 3);

    run(&workbench, "workbench.action.files.newUntitledFile", cx);
    for _ in 0..4 {
        wait(REFRESH, cx);
    }
    assert_eq!(calls.loads(), 3, "no read while another tab covers the board");

    run(&workbench, OPEN_TASK_BOARD, cx);
    assert_eq!(calls.loads(), 4, "a board that shows again reads at once");
    wait(REFRESH, cx);
    assert_eq!(calls.loads(), 5);
}

#[gpui::test]
fn requests_during_a_read_share_one_read_after_it(cx: &mut TestAppContext) {
    let (sources, calls) = sources(|| loaded(fixture::board()));
    let (workbench, cx) = open(sources, cx);
    workbench.update(cx, |workbench, cx| {
        for _ in 0..4 {
            workbench.refresh_task_board(cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(calls.loads(), 3);
}

#[gpui::test]
fn an_unchanged_board_does_not_draw_again(cx: &mut TestAppContext) {
    let (sources, _) = sources(|| loaded(fixture::board()));
    let (workbench, cx) = open(sources, cx);
    let changed = workbench.update(cx, |workbench, _| workbench.show_loaded_board(loaded(fixture::board())));
    assert!(!changed);
    let changed = workbench.update(cx, |workbench, _| workbench.show_loaded_board(loaded(Board::default())));
    assert!(changed);
}

#[gpui::test]
fn a_source_that_fails_is_one_line_over_the_rest(cx: &mut TestAppContext) {
    let failing = || Loaded { board: fixture::board(), errors: vec![(Source::Sessions, std::io::Error::other("claude not found")), (Source::TimeLog, std::io::Error::other("no such folder"))] };
    let (workbench, cx) = open(sources(failing).0, cx);
    assert!(drawn("task-board-errors", cx) && drawn(CHECKOUT, cx));
    let line = workbench.read_with(cx, |workbench, _| workbench.task_board.errors.clone()).unwrap();
    assert!(line.contains("claude not found") && line.contains("no such folder") && !line.contains('\n'), "{line}");
}

#[gpui::test]
fn an_empty_board_says_what_is_missing(cx: &mut TestAppContext) {
    let (workbench, cx) = open(sources(|| loaded(Board::default())).0, cx);
    assert!(drawn("task-board-no-sessions", cx));
    click("task-board-set-folder", MouseButton::Left, cx);
    assert!(workbench.read_with(cx, |workbench, _| !workbench.task_board_active()), "the link opens the setting");
}

#[gpui::test]
fn the_keyboard_reaches_groups_and_cards(cx: &mut TestAppContext) {
    let (sources, calls) = sources(|| loaded(fixture::board()));
    let (workbench, cx) = open(sources, cx);
    cx.simulate_keystrokes("down left");
    assert!(!drawn(API_CARD, cx), "Left collapses the first group");
    cx.simulate_keystrokes("right down down enter");
    cx.run_until_parked();
    assert_eq!(calls.activated.lock().unwrap().len(), 1, "Enter opens the focused card");
    assert_eq!(workbench.read_with(cx, |workbench, _| workbench.task_board.focused.clone()), Some(RowKey::Card("22222222-b".into())));
    cx.simulate_keystrokes("shift-f10");
    assert!(workbench.read_with(cx, |workbench, _| workbench.context_menu.is_some()));
}

#[test]
fn a_header_has_the_facts_of_its_task_and_what_a_collapsed_group_hides() {
    let board = fixture::board();
    let rows = rows(&board, &HashMap::new(), 0);
    let Row::Group(group) = &rows[0] else { panic!("a header first") };
    assert_eq!((group.title.as_ref(), group.status.as_deref(), group.details.as_ref(), group.time.as_deref()), ("Checkout redesign", Some("In Progress"), "SHOP-12  ·  P1  ·  Due 2026-01-09  ·  Shop", Some("2h 5m")));
    assert_eq!((group.sessions, group.blocked), (2, 1));
}

#[test]
fn every_state_has_its_own_icon_and_word() {
    let looks: Vec<_> = [SessionState::Busy, SessionState::Idle, SessionState::Blocked, SessionState::Other("paused".into())].iter().map(state_look).collect();
    for (index, look) in looks.iter().enumerate() {
        assert!(looks[index + 1..].iter().all(|other| other.icon != look.icon && other.label != look.label));
    }
    assert_eq!(looks[3].label, "paused");
}

#[test]
fn a_card_names_its_branch_else_its_worktree_and_its_age() {
    let mut session = fixture::session("1", "One");
    session.updated_at = Some(0);
    let card = card(&session, 5 * 60_000);
    assert_eq!((card.place.as_ref(), card.in_worktree, card.activity.as_deref()), ("main", false, Some("5 mins ago")));
    session.branch = None;
    session.worktree = Some("shop-12-api".into());
    session.updated_at = None;
    session.started_at = None;
    let card = super::rows::card(&session, 0);
    assert_eq!((card.place.as_ref(), card.in_worktree, card.activity), ("shop-12-api", true, None));
}

#[test]
fn minutes_read_as_hours_and_minutes() {
    assert_eq!([0, 45, 60, 125].map(duration_label), [None, Some("45m".into()), Some("1h".into()), Some("2h 5m".into())]);
}
