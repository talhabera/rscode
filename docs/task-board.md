# Task board

An editor tab that shows tasks as groups and the Claude Code sessions of the open folder as cards under them. It is a feature of this fork: VS Code has nothing like it, so there is no ledger row and no upstream file to match. The board is a general work board. No code, test, comment or commit names a company, a tracker or a personal path: folders come from settings, and a tracker is connected from outside by writing the notes.

## Where things are

- `task_board/src/model.rs`: `Task`, `Session`, `TimeEntry`. Shared by every part: change a type only together with its users.
- `task_board/src/board.rs`: which session and which minutes belong to which task.
- `task_board/src/store.rs`: the task notes. Lane `task-store`.
- `task_board/src/sessions.rs`: running sessions and their processes. Lane `task-sessions`.
- `task_board/src/time.rs`: the time log. Lane `task-time`.
- `task_board/src/lib.rs::load`: reads all three. One failing source is reported in `Loaded::errors` and does not hide the others.
- `task_board/src/fixture.rs`: made-up data for tests and for work on the look.
- `app/src/workbench/task_board.rs`: the tab, its command, its refresh and what a card does. `app/src/workbench/task_board/rows.rs` turns a board into rows, `app/src/workbench/task_board/view.rs` draws them, `app/src/workbench/task_board/activate.rs` brings another app to the front. Lane `task-board`.

The crate has no UI and no GPUI. Its functions block, so the app calls them on the background executor and never in a `render`.

## Task notes

One Markdown file per task in `taskBoard.folder`. The frontmatter is the state, and the file name is the title.

```yaml
---
type: task                # other types in the folder are skipped
status: in-progress       # inbox | next | today | in-progress | waiting | done
priority: P1
due: 2026-01-09
project: "[[Shop]]"       # shown without the brackets
area: Work
ref: SHOP-12              # the task's id elsewhere, any text
sessions:                 # linked session ids
  - 11111111-2222-3333-4444-555555555555
manualMinutes: 30         # time outside Claude sessions
---
```

- The notes belong to the user and other tools edit them too. A write changes only the lines of its own key. Unknown keys, comments, order, quoting, line endings and the body stay byte for byte.
- A write reads the file again right before it, writes a temporary file beside it and renames that over the note.
- A note that cannot be parsed is skipped. It is never rewritten.

## Which session belongs to which task

1. `sessions` of a note holds the session's id.
2. Otherwise the session's branch or worktree name holds the note's `ref` as a whole word.
3. Otherwise the session is unlinked, and the board shows it in its own group.

A session belongs to one task. A task can have many sessions, in many worktrees.

## Sessions

`<taskBoard.claudePath> agents --json` lists the sessions of the machine. The board keeps those whose `cwd` is in the open folder or in a worktree of its repository. The app matches a session to one of its terminals by process: the terminal's shell is among the parents of the session's process.

## Time

The time log has one note per session with `type: log`, `date`, `minutes`, `branch` and `session` (the id or its first eight characters). A task's total is the minutes of its sessions plus `manualMinutes`. Parallel sessions add up. The board only reads the log.

## The tab

- The rows are one list with one row height, so it lays out only what is in view. `app/src/workbench/task_board/rows.rs::rows` makes their texts when the board changes, not per frame.
- Drawing the tab starts the refresh loop (`app/src/workbench/task_board.rs::poll_task_board`). A tick that finds the tab covered ends it, and the next draw starts it again. A tick in a window that cannot be seen (minimized, covered, on another space) reads nothing. One read runs at a time: a request during a read is one more read after it.
- A read that changes nothing draws nothing, and one that does draws the editor part only.
- A click on a card looks for a terminal whose shell is among the parents of the session's process: first in this window, then in the app's other windows. Else it opens the link of the session's Warp tab (`task_board/src/sessions.rs::focus_url`). The terminals come first, because an app started from a Warp tab hands the link on to its own terminals. Else `app/src/workbench/task_board/activate.rs::activate_app` raises the nearest parent that is an app. That works on macOS only, and not for a session in a detached multiplexer: the multiplexer's server has no app above it. A notification says so.
- Link to Task moves the session: the new link is written first, then the links of other notes go, each by the id as that note has it. Unlink is off for a session that is on its task only through `ref`, because no note holds a link to remove.
- The tab reaches its data through `app/src/workbench/task_board.rs::Sources`, so a test gives it a board and sees what it asks for.

## Checks

- `cargo test -p task_board` for the model.
- `cargo test -p app task_board` for the tab.
