# ARCHITECTURE.md

Rules and invariants: what must stay true, and the non-obvious traps. Not auto-loaded. The code is the source of truth for module structure, `SPEC.md` for what is displayed, git for history.

- **No fix history, no measurement logs here** (`CLAUDE.md`). A rule may name the test that guards it.
- Planned work lives in GitHub issues.

## Crates

| Crate | What it is |
|---|---|
| `jade-core` | GPUI-free: vault, notes, link grammar (`link_scan`), math delimiters (`math_scan`), fence rules (`fence`), link resolution, rename, backlink context |
| `jade-app` | the GPUI app: `app/` (window, tabs, sidebar, dialogs, search), `text_editor/`, `theme/`, `settings/`, `debug_server/` |
| `jade-debug-protocol`, `jade-debug-cli` | the debug harness wire types and `jade-debug` |
| `jade-layout` | GPUI-free layout core (#130): block tree, height map and geometry; grows from #141 |

## Notes and the vault

- **Note text exists once.** `jade_core::Note` holds only id, path and title. The vault keeps the wikilink index and reads text from disk on demand. While a note is open, its only copy is the editor buffer. No `.clone()`/`.to_string()` of note text anywhere (`STYLE.md` rule 14). The vault-open scan keeps each note's distinct link targets only, never a whole file (guard: `opening_a_vault_does_not_buffer_a_whole_note`).
- **One grammar per concept.** Links: `jade_core::link_scan`. Math delimiters: `jade_core::math_scan`. Code fences: `jade_core::fence`. Every pass over note text (rendering, backlink index, rename, backlink context) uses these, so a `[[x]]` in fenced code is never a backlink. Differential tests in `preview` guard the agreement between rendering and `link_scan`.
- **One place decides what a link means:** `Vault::link_destination(from, kind, written) -> Destination` (`Note`, `File`, `External`, `SameNote`, `Missing`). Clicks, broken-link marking, backlink context and rename all ask it. A wikilink target is an exact id, else a case-insensitive id or title match (trailing `.md` ignored); several matches pick the shortest id, then the alphabetically first. A path link tries the note's folder, then the vault root. **Nothing outside the vault is ever returned.**
- **Rename rewrites links** (`Vault::rename_note_updating_links`, `rename_folder_updating_links`): every rewrite is planned against the vault as it is before the file moves, by the same resolution rules as clicks. A wikilink keeps `#heading`, `|alias` and a written `.md`; a path link keeps folders, extension, `#fragment` and `?query`. Open tabs are saved first and rewritten tabs reloaded.
- **Backlinks** come from the cached wikilink targets; backlink context reads the source files on demand and is cached per `content_generation`, so a frame does no file I/O.
- **Search runs on a background thread** (`Search::refresh` snapshots, spawns, drops results of superseded generations). **Never call `Vault::search` from `render`.** Search sees disk, so unsaved edits appear after the autosave.

## Tabs, saving, undo

- **At most one tab per note**; each tab owns its `Editor` (cursor, scroll, undo survive switching).
- **Autosave** is debounced (`AUTOSAVE_DEBOUNCE`, 500 ms) and writes only `dirty` tabs. Saves that must not miss the last keystroke ignore `dirty`, which can lag it: `open_note` saves the outgoing tab (`persist_tab`), vault renames and quit save all tabs (`persist_all_tabs`).
- **A save replaces a note whole or not at all** (temp file, then rename).
- **Saves are written by one writer thread** (`jade-core`'s `writer.rs`, owned by the `Vault`), in request order; a newer request for a note that has not started replaces the older. `Vault::request_save` queues the text; after the write, the writer scans it for links from the copy it holds, and the main thread applies those scans in request order (`apply_scans`, called by `take_save_outcomes`, `wait_for_saves` and every operation that moves notes), so a save never rescans on the main thread, a barrier waits for the scan as for the write, and an older scan never overwrites a newer one; the outcome comes back tagged with the tab's edit count, so a save clears `dirty` only if no edit followed it, and a failure that a later save of the note followed is passed over. The main thread waits only at barriers: `read_note` (that note), `persist_tab` for closing or switching a tab and `close_anyway` (that note), `persist_all_tabs` for quit and renames, and every vault operation that moves, deletes or reads other notes from disk. Search and backlink contexts go stale when a write completes, not when it is requested. A writer that dies fails every pending and later save. Guards: `writer.rs` and `vault/writes.rs` tests, `app/save_failure_tests.rs`.
- **A rename does not hold up a frame.** The move and the plan are the barrier; the rewritten links are queued on the writer and not waited for (`Renamed::rewritten` = queued, tagged `REWRITE_TAG`). A rewrite that fails comes back as an outcome and the user is told; a later save of the note replaces a rewrite that has not started. Open tabs of rewritten notes take the new text from `Renamed::texts`, not from the disk. Not met yet (#256): the next rename or delete waits for these writes (about 75 ms for 200 notes), and `persist_all_tabs` writes every open tab (20 ms with 20 tabs). Failed rewrites are told in one dialog once the writer is idle. Not met yet (#254): planning reads and scans every note on the main thread, 54 ms for 200 notes of 20,000 words. Guards: `writes.rs` tests, `vault_operations` bench (rename).
- **A save does not copy the note text.** `EditorBuffer` shares its text (`Arc<String>`); `snapshot()` is a count, and the writer reads that snapshot. An edit copies the text only while a snapshot is still held (a save being written), once, with its spare room; `text_mut` is the only way into the text. Guards: `buffer/shared.rs` tests, `writes.rs` (no copy), `allocations` bench (`save snapshot`).
- **A failed save never marks a note clean, and the user is told.** The tab stays `dirty` (the next autosave retries), the dialog comes once per run of failures per note, and a vault rename does not go on (one dialog names every failed note). Closing the tab, opening another note over it and closing the window (the only way to quit) ask "close anyway / cancel" instead (`Closing`); cancel changes nothing. A tab is dropped only after that note's pending saves were waited for, so a late result never meets a new tab (#248). One question is open at a time, and that state ends with the question's dialog however it closes (#262). Not met yet (#260): a quit that skips the window (the harness's, a macOS platform quit) cannot ask and loses a failed save unannounced. Guards: `app/save_failure_tests.rs`, `app/close_anyway_tests.rs`, with the `SaveFails` fault.
- **Undo entries are deltas** (replaced range plus removed text); bursts of same-kind edits coalesce; the stack is capped at `UNDO_STACK_CAP`. Undo and redo report the `TextEdit` they applied, so derived state is patched like for any edit.
- **`EditorBuffer` grows in chunks** (`TEXT_GROWTH_CHUNK`), not by doubling.

## Settings and themes

- **A bad setting never panics.** Each `config.toml` key is judged alone: missing, mistyped or out of range gives that key its default and one notice. `CONFIG.md` documents every key and `config.sample.toml` lists the built-in values; a test keeps the sample equal to the defaults, so a new key goes into both files.
- **A layout setting that changes** bumps `settings::layout_generation`, and every layout cache compares it with its own. A paint-only change just repaints. A new key counts as layout until listed as paint-only.
- **Themes colour; they never change layout.** A bad theme logs and falls back to the built-in Jade Light. All UI colours come from the palette (`ThemeEngine::color`/`faded`, `text_editor/colors.rs`): a test bans colour literals in the UI files it lists, **so add every new UI file to that list** (`theme/tests.rs`). A new role gets an entry in `MAPPING`, `assets/themes/FORMAT.md` and the contrast check; element roles fall back to the role they follow.
- **Config dir:** `JADE_CONFIG_DIR`, else `target/jade-dev` in debug builds, else the OS config dir plus `jade/`. Only `run()` reads the environment; tests pass directories.

## Rendering: the new core (#130)

What is displayed is `SPEC.md`. How it is built:

- **Pipeline (one chain):** text change → block tree (reparse the affected window until it matches the old tree) → inline content of the affected blocks → their heights → height map → anchor and view state carried along. Nothing else is invalidated, except the cross-block dependencies listed in `SPEC.md` §8.
- **A block type owns everything about itself:** `estimate(width)`, `measure(width)`, `paint`, and the four geometry questions (position → caret rectangle, point → position, movement, selection rectangles). **No other code computes positions inside a block**, and shared code (document, height map, frame, scrolling) **never branches on block type**.
- **Frame phases:** the editor element fills its pane, so `prepaint` gets this frame's width from its bounds; the layout step stays empty. **`prepaint` is the only place layout state changes**: it lays out the visible blocks plus about two screen heights of look-ahead exactly, applies the scroll anchor and builds an immutable frame snapshot. **`paint` only reads the snapshot**; GPUI's per-frame registrations that must happen there (`handle_input`, `set_key_context`, `on_action`, `on_key_event`, `on_mouse_event`, `set_cursor_style`) are not editor state. Input handlers read the snapshot of the frame on screen.
- **Background work** (exact measurement after open or a width change) reports back through `defer`/`on_next_frame`: a `notify` made during `prepaint` schedules no frame.
- **Scrolling:** the position is an **anchor**, (block, offset), never a pixel total, so heights changing above the reader cannot move the view. The block type decides what its offset is attached to and translates it after a remeasure. Totals are read only for the scrollbar, which is always visible and has its own gutter. Positions in the height map are `f64`: at document heights in the millions of pixels, `f32` cannot hold fractions of a pixel.
- **Fence and `$$` grammar is written twice.** `jade-layout`'s `blocks/classify.rs` follows `SPEC.md`; `jade_core::fence` and `math_scan` serve the old path. One grammar per concept: **not met yet**, resolved in stage 10 when the old path is deleted. Until then, change both together.
- **Height map:** a balanced sum tree over blocks (log-time insert and remove).
- **Frame budget** (`CLAUDE.md`), with one exception: the first frame after opening a note and the first after a width change may take up to 33 ms. A visible block is never drawn from an estimate.

## Rendering: the old line-based path (deleted in stage 10, #153)

Until the switch, the old path receives fixes for crashes and data loss only (`CLAUDE.md`). For such a fix these rules still hold; the old details are in `git show 838dc96:ARCHITECTURE.md`. This section goes with the old path (#153).

- **`LineState::of`** is the one place a line's display state is derived; painting, hit-testing, row counts and IME bounds all build it there.
- **Edits patch, never rebuild:** every edit reports a `TextEdit` to `Editor::record_edit`, which patches `DocumentCache`, `RowCache`, `LinkTable` and `DocStats` from one `EditPatch`. Randomized patch-versus-fresh tests guard each.
- **Row heights** change only through `RowCache::update`, `invalidate`, `verify` and `correct_late`.
- **Cold per-line passes** above 1 MB go through `lines/chunks.rs` (`map_line_chunks`), threaded over whole-line runs.

## GPUI and UI gotchas

Guards: `gotcha_tests.rs` (traps of GPUI itself) and the `app/tests.rs` tests named below.

- An element's global id is the path of its `ElementId`s; plain divs add nothing. The same id under two id-less parents loses the click (`the_same_element_id_in_two_panels_loses_the_click`): namespace ids per site (`"folder-{id}"`, `"search-result-{id}"`, `"backlink-{id}"`).
- Raw `window.on_mouse_event` listeners are not hitbox-aware: Down and Move must bail on `window.has_active_dialog(cx)` (`a_press_while_a_dialog_is_open_does_not_reach_the_editor`).
- Dialog Enter dispatches to `.on_ok(...)`, not to the footer button: give it the same logic (`pressing_enter_in_the_rename_dialog_confirms_it`). `AlertDialog` wires it already.
- Command palette: a global `KeyBinding` plus `cx.on_action` (an element's `.on_action` only sees the focused path; `ctrl_p_works_regardless_of_current_focus`). `Command` never focuses itself: call `CommandState::focus` (`confirming_open_settings_closes_the_palette_and_opens_settings`).
- A `None`-context `KeyBinding` fires only with a focused element, and a div takes focus only with `.track_focus()` (`a_none_context_binding_needs_a_focused_element`).
- Tab uses the `InsertTab` action in the `"TextEditor"` key context, bound after `gpui_kit::init` so it out-ranks the global focus-next binding. Windows without `key_bindings()` insert nothing (`tab_inserts_nothing_in_a_window_without_the_editor_bindings`).
- Icons come from `JadeAssets` (`.with_assets(..)` in `app/mod.rs`): Jade's extra Lucide icons in front of `gpui_kit::assets::Assets`.
- Wayland window icon: GPUI's `WindowOptions.icon` is X11-only, so on Wayland the icon comes from the `app_id` (`APP_ID` = `jade`) matching `packaging/jade.desktop`.

## Headless UI tests

`cargo test -p jade-app -- --test-threads=1`.

- Clickable or findable elements need `.test_support()` (`TestSupportExt`) plus `.id(...)`; `window.find` panics on a missing id.
- Dialogs, dropdowns, searches and socket replies settle asynchronously: `cx.run_until_parked()` between separate `cx.update_window(...)` calls (`alert_dialogs_are_driven_with_enter_and_escape` fails without it).
- Import gpui-kit items explicitly: with `test-support`, `use gpui_kit::*` brings a `test` macro that shadows `#[test]` and hits the recursion limit.
- `window.press` sends a bare key; `window.dispatch_keystroke` adds simulated text for Enter, Tab and Space, so an Enter through it inserts twice, unlike the real Linux platform (`dispatch_keystroke_adds_text_for_enter_and_a_bare_key_down_does_not`). Send Enter via `window.dispatch_event(PlatformInput::KeyDown(..))` when measuring it.
- `test_alloc.rs`: `reset()` rebases `peak` but must never zero `current` (`reset_rebases_the_peak_but_keeps_the_live_bytes`).
- Shared helpers: `text_editor/test_support.rs` (seeded `Rng`, `apply_edit`, `random_edit`); `bench_api::Toggle` is the insert-then-undo edit every bench loop alternates. A fuzz test that finds a panic in core code is a real bug.

## Verifying performance and memory

- **A fix is done only when a test drives the real input path** (`window.dispatch_keystroke`, `scroll_handle().set_offset` plus `render_frame`), not just the function underneath.
- Paint and mouse closures read text and derived state through the editor entity, never through per-frame copies.
- Guards to keep green: `opening_a_huge_note_keeps_live_memory_bounded`, `search_results_are_cached_until_something_changes`, `line_count_changing_edits_do_not_rebuild_the_document`, `first_keystroke_in_a_huge_file_does_not_reallocate_the_document`, `real_keystrokes_in_a_huge_file_do_not_churn_the_whole_document`, `real_keystrokes_in_a_huge_file_keep_undo_memory_bounded`, `scrolling_through_a_huge_file_does_not_leak`.
- Real app: `JADE_MEMORY_LOG=1 cargo run -p jade-app --release --features debug-socket` logs RSS every 2 s.

## Debug harness

Its rules are in `DEBUG_HARNESS.md`.

## Fixtures

- `crates/app/benches/fixtures/large_markdown_stress_test.md` is the performance fixture.
- `vault/Markdown Showcase.md` (local, gitignored) is updated in the same change that adds or changes a displayed construct.
