# Portside design

A strip in the Windows taskbar, right of agent-usage-overlay, showing the local dev servers you have running and starting the projects you saved. Every size and color lives in [`src/theme.rs`](../src/theme.rs); this page says what each state looks like and how it behaves.

## What counts as a server

A TCP port listening on localhost, or on every address (`0.0.0.0`), whose process is a dev runtime (node, bun, deno, python and similar). Each server shows its project folder name and port, for example `portside :3000`. A confirmed start uses the saved folder. Other servers use the recovered launcher's working directory or the process's own. A server started elevated hides its folder, so it shows the runtime's name. Servers are ordered by port.

Portside groups listeners from the same project folder and port into one server. Two folders with the same name and port keep separate rows and stop targets.

## Terms

- **Running:** a server the scanner sees now.
- **Default:** a project the user added, in an order the user sets. It may be running or stopped.
- **Past run:** a project Portside saw running earlier that is stopped now and is not a default.
- **Strip's server:** the running server the strip currently shows.

A project is one working directory. `%APPDATA%\Portside\projects.tsv` stores the defaults, the running projects and the latest 10 past runs, and it stays after uninstall.

## The strip

The strip is the label: one hover rect holding, left to right, the globe, count, name and port. With one or more servers the strip keeps the width of the two-or-more state, so it never shifts along the taskbar. With none it shrinks to the globe and the padding around it, so it covers no more of the taskbar than it shows. The strip's left edge stays put across these widths.

```
(globe) 2/3  portside :3000
```

The count, name and port are all `STRIP_SIZE`, agent-usage-overlay's text size, so they share one baseline.

- **Globe:** the Segoe Fluent Icons Globe glyph (`GLOBE`) at `ICON_SIZE` in `TEXT`, centered vertically. `GLOBE_TO_TEXT` separates it from the count, or from the name when there is no count.
- **Count:** the position and total among running servers (`2/3`) in `TEXT_DIM` with tabular digits, right-aligned in the width of the total written twice (`12/12`) so cycling never moves the name. `COUNT_TO_NAME` separates it from the name.
- **Name and port:** the name is `TEXT`, the port `TEXT_DIM`. `NAME_SLOT_W` is reserved for them, so cycling never moves anything. A long name is cut with "…"; the port never is.

## Interaction

- **Hover the label:** a rounded `HOVER_ALPHA` background that hugs the globe, count, name and port. The empty space to its right does nothing. With no servers running and at least one default, the globe alone is the label and takes this background.
- **Scroll anywhere on the strip:** scrolling down moves to the next running server, scrolling up to the previous. It wraps around.
- **Click the label:** open the server over HTTP in the default browser. An IPv4 loopback listener opens at its address; an IPv6 listener or a server listening on every address opens at `localhost`. If another server shares its port, an IPv6 or wildcard listener opens at its family's loopback address (`[::1]` or `127.0.0.1`) instead.
- **Middle-click the label:** stop the server it shows, as if you pressed Ctrl+C in its terminal, so every process in that terminal gets the Ctrl+C. A server without a terminal, or one still running two seconds later, is ended along with every process it started. Nothing shows while it stops; it leaves the strip within a second of exiting. If it can't be stopped (an elevated server), nothing happens.
- **Pressed:** the hover rect drops to `PRESSED_ALPHA` while the left or middle button is down.

## Server menu

After the pointer rests on the label for `SHOW_DELAY_MS`, the menu opens if it has a row besides the strip's server, or the strip's server has a branch to show. With one server running, no branch and no stopped defaults there is no menu, and an open menu closes if its rows drop to that. With no servers running and at least one default, hovering the globe opens it.

Its bottom edge touches the top of the label's hover rect, with left edges aligned. Each view fits its widest row plus `PAD` and `BORDER` on each side. A project row includes its side padding, name, branch, any visible line counts, `NAME_TO_PORT_MIN`, port and controls. In the server menu, the VS Code button supplies the right padding. `Close defaults` counts at its text width plus side padding. There is no minimum panel width or dependency on the strip's width. Switching views can change the panel width. `NAME_TO_PORT_MIN` is 44 screen pixels at 150% Windows scale, including the spinner slot and its gap before the port. Nothing limits the panel to the screen. The label keeps its hover background while the menu is open.

Above the line are running servers that aren't defaults, ordered by port. Below it are the defaults, in the user's order. The line is `LINE_H` of `MENU_BORDER`, with `LINE_MARGIN` above and below, inset by `ROW_PAD_X`, and it appears only when both groups have rows. The strip's server always has a row, in its normal place.

Opening Portside from Windows Start opens the same eligible server menu and focuses its first available action. Tab and Shift+Tab cycle through row bodies and enabled VS Code buttons in display order. Enter or Space activates the focused action. Escape or switching apps closes the menu.

Hovering opens the menu without taking keyboard focus. When the taskbar gains focus, a hover-open menu stays visible and clickable.

Both menu views use the strip label’s 4-DIP corner radius (`HIT_RADIUS`) and 5 DIPs of padding (`PAD`) inside the border. Each 28-DIP row (`ROW_H`) centers 13-DIP text (`MENU_SIZE`) with 6 DIPs above and below the text line and 8 DIPs on each side (`ROW_PAD_X`).

- **Row styles:** name left, port right, at `MENU_SIZE`. A running row's name and port are `TEXT`. A stopped row's are `STOPPED`, and it shows its last port. A row that isn't a default is italic.
- **Branch:** each running, stopped or starting entry shows its folder's current Git branch after the project name, separated by ` · `, for example `Portal.Frontend · scheduler-prep`. Running entries use their launch folder; other entries use their saved folder. The port stays right-aligned, with `NAME_TO_PORT_MIN` separating it from the combined label. The branch and separator use the italic face at `MENU_SIZE` and the row's color: `TEXT` while running, `STOPPED` while stopped or starting. Both menu views fit the full label, including past runs in the toggle view; the taskbar strip stays name-and-port only.
- The server menu shows **Git line counts** after the branch on running, stopped and starting rows, as in `design-kit · main  +22 −9`. Use regular 12-DIP tabular digits (`DIFF_SIZE`), muted green `DIFF_ADDED` for additions and muted red `DIFF_REMOVED` for removals. Leave 9 DIPs (`BRANCH_TO_DIFF`) before the first visible count and 5 DIPs (`DIFF_GAP`) between two counts. Omit each zero and its spacing.
- The totals compare the entire worktree with its last commit, combining staged and unstaged edits. A new file counts once staged, including any subsequent edits. Binary-only changes and pure renames contribute zero lines. A clean checkout or a branch before its first commit shows the branch alone.
- **Detached checkouts:** when no branch is selected, exactly one local branch pointing at the checkout's commit supplies its name; zero or multiple matches show `detached`. Remote references and tags do not count. An inferred name can change or become `detached` when branches move, even if the checkout does not. Portside never fetches, switches or deletes branches.
- **Git refresh:** The menu shows names and ports immediately, then adds branches and counts as each lookup finishes. If the only row is a running server, opening waits for its branch check. Defaults also checks past runs and shows branches without counts.
- Closing the menu cancels pending Git work. Portside starts no more lookups until the next request to open the menu. It reuses cached branches and counts only if Windows confirms the worktree and its Git data are unchanged.
- While the menu is open, edits and commits trigger a background read. Rows keep their counts until the new totals are ready. If files keep changing during reads, two consecutive matching results confirm the update. A failed read clears that checkout’s counts. Where Windows cannot watch a folder, Portside polls for counts and reads them again on opening. Branches without a confirmed result are rechecked after three seconds. Updates wait until any press or drag ends.
- A branch names the current checkout, which may differ from the server's compiled output. If Git or the checkout is unavailable or a branch lookup fails, Portside clears the branch and keeps the name and port. Each folder lookup shares a two-second deadline across its Git commands. Portside never writes branch labels to project history.
- **A default's server:** unless a start is pending, a default uses the server in its folder on its last port, or one running its saved command on another port. That port becomes its last port. Any other server in its folder is a running row of its own.
- A row under the pointer or with keyboard focus uses the `HOVER_ALPHA` background.
- Pressing or releasing the left or middle button over the counts leaves the row inactive. This area spans the full row height from the first sign to the last digit. The port and the space on either side of the count group belong to the row body. Keyboard focus skips the counts, and the row exposes their totals to screen readers.
- **Click a running row:** opens that server and makes it the strip's server.
- **Click a stopped default:** it starts hidden, with no window. A spinner appears `ICON_TO_TEXT` left of the port, and the name and port stay dim and in place. The body ignores repeated starts while the VS Code button stays available.
- The server menu places a full-height VS Code button after each port. Its `EDITOR_ICON` ribbon is centered in `EDITOR_W`. Only hovering or focusing the button brightens it from `TEXT_DIM` to `TEXT` and gives it the `EDITOR_HOVER_ALPHA` background. See the [VS Code button specification](vscode-button.spec.md).
- The button opens the Git worktree root for the running or saved folder. If Git cannot identify a root, it opens the folder itself. An unavailable editor or unreadable folder disables the button. Middle-clicking the button has no effect. Launch failures are silent.
- **Spinner:** a `SPINNER_SWEEP` arc of radius `SPINNER_RADIUS` and stroke `SPINNER_STROKE` in `TEXT_DIM`, centered in `SPINNER` and turning once per `SPINNER_TURN_MS`.
- **A start finishes** when exactly one server from that launch listens on the saved port. If none does, exactly one server from that launch must match the saved folder, command and role (outer or nested). Its row brightens, the strip selects it, and the browser opens its actual port once.
- **A start times out** after 60 seconds without a match. The spinner stops, the row stays dim, and Portside silently ends every process from that start, even if the launcher has exited.
- **Start command:** the server's own executable and arguments, in its working directory, with every `node_modules\.bin` from that folder upward and the executable's folder first on `PATH`. A wrapper runtime, such as a venv's `python.exe`, is saved at the topmost parent with the same executable name and working directory. A server started by another listening server in its folder saves the outer server's command, so starting it starts both and waits for the inner server's port.
- **Recovering a launcher:** extend that command to an observed npm, pnpm or Yarn script runner in the same or an enclosing folder, preserving its executable, arguments and working directory together. Only `cmd.exe` wrappers with optional `/d` and `/s` followed by `/c` bridge runners. Stop extending at an unknown process, interactive shell, missing metadata, exited or reused process, cycle, or eight parents from the server. Keep the best command already found and preserve the distinction between an outer listening server and its inner server. Shell history and shell variables aren't saved. Existing defaults keep their saved commands.
- **Middle-click a running row:** stops that row's server, as on the label, without making it the strip's server. A default stays in its place, dim.
- Exit leaves hidden servers running. When Portside reopens, it detects their folders again, so a preview can appear under its subfolder's name.
- A hover-open menu closes after the pointer stays outside both the label and the menu for `HIDE_DELAY_MS` (500 ms). A menu opened from Start stays open when the pointer leaves. Right-clicking the label or menu opens the strip’s context menu.
- Nothing else is in the menu: no title, hints or footer.

## Toggle view

The same panel in the same place as the menu, opened only by right-click > Defaults. It stays open when the pointer leaves. It closes by clicking outside, by right-click > Defaults, or by Close defaults. A left- or middle-click on the strip counts as outside and then acts as usual. A right-click on the strip keeps it open.

Top to bottom, with `ROW_GAP` between rows:

1. The latest 10 past runs, most recent first, then running servers that aren't defaults. Each is a `ROW_H` row with name, port and `ADD` at the right. A stopped past run has `CLEAR` at the left; a running or starting row leaves that space empty.
2. The defaults, including the strip's server when it is one. Each is a `ROW_H` row with the drag handle at the left, name, port and `REMOVE` at the right. Every project row reserves `ACTION_SIZE` at the left, with `ICON_TO_TEXT` before the name, so names align.
3. A `ROW_H` row with `Close defaults` centered at `MENU_SIZE`, in `TEXT_DIM`.

The line, as in the menu, separates these groups where both sides have rows. Names, branches and ports follow the menu's row styles.

- **Plus and minus:** `ADD` and `REMOVE` at `ACTION_SIZE`, inset by `ROW_PAD_X`, with `ICON_TO_TEXT` between the port and the icon. They apply immediately, and there is nothing to cancel.
- **Plus** moves the row to the end of the defaults. It takes that row's port and command, so each running server of a folder that isn't a default has its own plus.
- **Minus** moves a running row above the line, and a stopped row to the front of the past runs.
- **Clear:** the Segoe Fluent Icons Clear glyph (`CLEAR`), a plain × at `ACTION_SIZE`, centered in the left column. Clicking it immediately forgets that stopped past run and keeps the view open. The entry stays gone after a restart, but a future run in its folder records it again. Defaults and running or starting rows cannot be cleared.
- **Drag handle:** two drawn bars `HANDLE_W` wide and `LINE_H` high, centered at `HANDLE_BARS` in a `HANDLE_H` box, horizontally centered in the left column.
- **Dragging the handle** reorders defaults, and only within the defaults. Rows move as the pointer does. That order is the menu's order, and it survives a restart.
- Clicking the rest of a row does nothing, and a middle-click does nothing anywhere in the view.
- Hovering a row gives it `HOVER_ALPHA`, and its icons turn `TEXT`. Hovering Close defaults gives that row `HOVER_ALPHA`, and its text turns `TEXT`. At rest, every icon is `TEXT_DIM`.
- Other servers in a default's folder and elevated servers aren't listed here.

## States

| State                   | What shows                                                               |
| ----------------------- | ------------------------------------------------------------------------ |
| Two or more servers     | Globe, count, name and port                                              |
| One server              | Globe, name and port; no count, and a menu with a branch or stopped default |
| No servers, defaults    | Only the globe, in `GLOBE_EMPTY`; it hovers and opens the menu           |
| No servers, no defaults | Only the globe, in `GLOBE_EMPTY`; nothing hovers                         |

Right-click anywhere opens win-taskbar-host's menu: Portside's Defaults and Exit items, Windows' separator, then the host's Move. Defaults has a check mark while the toggle view is open, and clicking it opens or closes the view.

## App icon and name

The icon is the strip's globe (`GLOBE` in `TEXT`) with a thin `TASKBAR` outline and no tile, stored in `assets/portside.ico` at 16, 20, 24, 32, 40, 48, 64 and 256 px. The outline keeps the white globe visible on light backgrounds. At 24 px and below the outline can't fit between the globe's lines, so the globe's disk is filled `TASKBAR` instead. Windows shows it for the exe in File Explorer, the Start menu shortcut and Search, Task Manager and Settings > Apps > Startup.

Those places name the app Portside, published by Leon Björklund, instead of portside.exe. Both come from the exe's version info, whose version is `Cargo.toml`'s.

## Updates

An installed Portside checks GitHub for a newer stable release in the background and upgrades itself. Nothing shows while it does: no prompt, notification or setting. The strip leaves for a few seconds while Portside restarts, then returns in the same place. A copy that was not installed by the installer, such as a build from source, never updates.
