# Live Git diff counts in the server menu

This plan predates the change to keep counts ready while the menu is closed. The current refresh behavior is in the [server menu specification](design/spec.md#server-menu).

## What the menu shows

The normal server menu, opened by hover or from Windows Start, shows the current checkout’s line counts on one row.

```text
design-kit · main  +22 −9       :8000  [VS Code]
```

- Show additions first and use the minus sign `−` for removals. Each zero takes up no space. A clean checkout shows just the project and branch before its port. A non-Git folder shows the project and port.
- Use the running server’s launch folder or the stopped default’s saved folder. Keep showing its counts while a default starts. The feature belongs to the server menu. Past runs appear in the separate Defaults editor. [Row selection and folder lookup](src/ui.rs)
- Left- and middle-clicks on the numbers do nothing. Leon selected “Keep the existing right-click menu”. My choice for a checkout before its first commit is to show the branch alone, since there is no commit to compare against.

## Read Git’s line totals

1. Reuse the hidden Git process runner in `src/branches.rs`. It already removes inherited Git overrides, limits output, enforces a two-second deadline and reaps canceled children. Let the existing worktree-root lookup accept the diff worker’s cancellation and deadline internally. Preserve its existing entry point for the VS Code button. [Git reader](src/branches.rs) · [Editor caller](src/editor.rs)
2. Compare the whole worktree with its own `HEAD` in one operation. A line staged and then removed again contributes zero if the file matches the commit. An ordinary untracked file contributes nothing. Once staged, its current contents count, including later edits. Linked worktrees use their own checkout and index. [Git diff reference](https://git-scm.com/docs/git-diff)

   ```text
   git -C <worktree-root> --no-optional-locks --no-lazy-fetch -c diff.autoRefreshIndex=false diff --shortstat --no-color --no-ext-diff --no-textconv --find-renames HEAD --
   ```

3. Set `LC_ALL=C` on the diff child. Read the unsigned line totals from the `(+)` and `(-)` fields and ignore the file count. A successful empty summary or an omitted side means zero. The single summary line fits the existing output bound even with many changed paths. Binary-only changes and pure renames add no lines. Missing Git, missing commits, failed reads and timeouts clear the affected counts independently of the branch label. [Git’s summary implementation](https://github.com/git/git/blob/master/diff.c) · [Git process options](https://git-scm.com/docs/git)

## Refresh while the menu is open

- Keep the existing branch worker available to `Branches::prioritize`. Windows Start and the single-server hover menu use the branch to decide whether the menu can open. On the first successful normal `State::show_menu`, request counts immediately without delaying the first paint. [Menu opening and refresh](src/ui.rs)
- Use one cancellable background diff worker and the existing one-second `POLL` timer. Collect visible item folders through `menu_rows` and `row_dir`, using the rows with a branch to display. Deduplicate folder paths using the existing Windows comparison. Resolve roots off the UI thread and share one diff result per worktree per pass, including across ports and nested project folders. Keep counts in memory.
- Consume completed results on the poll and start the next pass when the previous pass finishes. Apply results only to the current menu opening, folder and branch. Prune removed rows. Closing the menu or entering Defaults cancels the pass and clears its display cache. Reopening requests fresh values.
- Apply changed totals with branch changes through `show_menu`, which remeasures the popup, positions its controls and rechecks the pointer. Use the existing press/drag guard before changing displayed geometry. A completed commit clears the counts on the next successful refresh, even if the server list stays the same. [Refresh, presentation and close paths](src/ui.rs)

## Draw the row and handle input

- Use the 28-DIP single-line layout from the current study. Put its values in `src/theme.rs` and mirror them in the preview. Use regular 12-DIP Atkinson Hyperlegible with the existing tabular-digit feature, muted green `#A4CBA4` for additions and muted red `#D6A4A1` for removals. Leave 9 DIPs after the italic branch when a count is visible and 5 DIPs between two counts. Apply each color by sign, including rows with only removals. [Theme](src/theme.rs) · [Row layout study](design/preview/row-layouts.css)
- Share the measured count runs and their bounds between `row_width`, `paint_item` and `menu_move`. Fit the widest complete row at the current DPI. The existing `NAME_TO_PORT_MIN` follows the last visible count and reserves room for the starting spinner. The right-aligned port and trailing VS Code button keep their existing positions relative to the right edge. The existing renderer measures and draws each run. [Native row layout](src/ui.rs) · [Renderer](src/render.rs)
- In the normal menu, give the count group a passive pointer zone before the body fallback. Preserve row hover. A press or release over a count must never open, start, stop or select a server, including gestures crossing between a count and the body. The port and surrounding body retain their actions. Keep the existing body and editor keyboard controls, and expose readable totals through the existing row or body description. Native child buttons already pass pointer hits to the menu. [Pointer and keyboard handling](src/ui.rs) · [Native controls](src/menu_controls.rs)

## Update the spec and preview

Update the server-menu width, branch, refresh and click rules in [the design spec](design/spec.md). Add the same conditional counts to the canonical [preview row](design/preview/menu.js) and [menu styles](design/preview/menu.css). Put the visible counts outside the body button’s pointer event path so clicks cannot bubble into its open, start or middle-click handler.

Use existing canvas examples for mixed, one-sided, clean and non-Git rows, including a stopped default. Build on the local edits in `canvas.css`, `canvas.js`, `index.html`, `row-layouts.css` and `row-layouts.html`. Keep the comparison page’s Original example count-free and its sample toggle working on the other layouts. Use one count group per row in both the main preview and the comparison. [Fixtures](design/preview/canvas.js) · [Comparison page](design/preview/row-layouts.html)

## Implementation and acceptance

Use parallel subagents with distinct file ownership. One owns the Git reader, worker and its tests. One owns native refresh, layout and input in `src/ui.rs` and `src/theme.rs`. One owns the spec and preview. Agree on the worker’s request, result and cancellation interface first. The lead integrates the patches and reviews the combined diff for stale results, click-through and unrelated edits.

- **Regression coverage.** Use the temporary Git repository fixture in `src/branches.rs` for a staged edit partly undone in the working tree, a new file before and after staging, and a final clean commit. Extend nearby worktree and stale-result coverage where those paths change. Keep the tests sized like their neighbors.
- **Integration checks.** The lead can run `cargo clippy --all-targets -- -D warnings` for lint and `cargo build --release` for compilation. Leon runs `cargo test`.
- **Visual and interaction checks for Leon.** Keep the native menu open while editing, staging and committing in a running and a stopped project. Check one-sided counts, a clean row, a non-Git row and the starting spinner. At normal and scaled DPI, check the port and ribbon alignment in the native menu and preview. Click each count with the left and middle buttons, then try the body, port, ribbon, right-click menu and keyboard actions. Close and reopen after an edit to check that the previous totals do not flash.
