---
name: jade-debug
description: Drive and observe the live Jade app (click, type, scroll, read editor text, frame times, paint trace) through its debug socket with the `jade-debug` CLI. Use to reproduce or verify UI behavior, rendering bugs, performance and memory in the real app instead of guessing from unit tests.
---

# Debugging the live Jade app

Full reference: `ARCHITECTURE.md` "Debug harness". The loop:

```sh
cargo build --release -p jade-app --features debug-socket && cargo build --release -p jade-debug-cli
J=target/release/jade-debug
$J launch /abs/path/to/vault        # runs the app on a COPY of the vault; prints pid, socket, copy path
export JADE_DEBUG_SOCKET=/tmp/jade-debug.sock   # the default socket launch uses
$J targets                          # what is on screen, by name, with bounds
$J script <<'EOF2'
click note-Big
focus
type hello\nworld
text 0 40
state
EOF2
$J quit
```

`jade-debug help` lists every command. Targets are names like `note-Big`, `new-note`, `editor`; mouse commands also take `x,y`.

## Looking at pixels (headless mode)

`$J launch VAULT --headless [--size 1100x700]` runs the app without a window, on a GPU-rendered headless frame, so these work and the desktop does not matter:

```sh
$J capture editor-pane --out /tmp/x.png     # a PNG; read it with the Read tool to see the screen
$J facts editor-pane grid:48x14 bbox rows    # small numbers instead of an image
$J expect editor-pane empty:0,40,530,25 ink:0,0,130,25 color:5,100,#24273a
```

Coordinates are logical px relative to the element. Prefer `expect` once you know what should be there (it exits non-zero and prints what it measured); use `capture` to look when you do not, `facts rows`/`grid` to see layout, gaps and overlap without an image. `--rect X,Y,W,H` crops, `--scale 0.5` shrinks a capture. On a live window these commands error and say to use `--headless`. The app must be built with `--features debug-socket`.

## Fuzzing

`$J fuzz --seed 1 --runs 20 --steps 200` starts its own headless apps (build as above) sends random input and checks after every step. It reports a lost focus, a key or press nothing used, an edit or scroll that did nothing without a reason, a step that is no edit and wrote anyway (`text-state` shows who wrote), and typed text that did not arrive whole; the report says how many `type` steps it could check. Every 20 steps it reports an undo or redo that did not give back the text it had to, and a file that differs from the editor after the autosave. A headless app never autosaves by itself: `advance-clock 1000` makes it; the fuzzer also does it between steps and counts how often that fell between two edits. Each finding names the command that repeats it and lists its last steps with their replies; `--trace` prints every step. Frame times count only for a `--release` app (`$J build` says which is running). `--bin target/debug/jade-app` also checks the debug assertions.

## Rules that save time

- **Never debug on the real vault.** Typing autosaves. `launch` copies by default; keep it that way.
- **The window must be visible.** An occluded window gets no frames: input is unconfirmed (error after 3s), `paint`/`frames` stay silent. Ask the user to leave it in front; do not move their windows or take screenshots of their desktop.
- **Use `focus` to give the editor the keyboard.** `click TARGET` aims at the centre of the target's visible part, so `click editor` hits whatever the note shows there (a checkbox toggles, a column divider keeps the focus).
- **Read the reply to every input:** `consumed: yes|no|unknown`, `on <element>` for pointer input, `focus: before -> after`, `revision: before -> after` as `EDITOR/EDITS` (the second number counts edits, the first changes when another note is shown). Keys act on whatever has the focus, so check it before `backspace` or `enter`. `unknown` means a widget that does not say; check its effect. `unchanged: ...` is the editor saying why it left the text alone (`nothing to undo`, `at the edge of a table cell`). `type` errors if its text was lost and no reason was given.
- `clipboard TEXT` then `key ctrl+v` pastes; `resize 900x600` resizes the window.
- **Replies mean painted.** Input commands answer after the window painted their effect, so consecutive commands are race-free; `list_targets` always shows the last painted frame.
- **Verify, don't assume**: `text` reads the buffer back, `state` gives cursor/selection/scroll/focus, `app` gives note/tab/search/dialog open. `invariants` fails and lists what is wrong with the editor's state or the frames since the last time.
- **Dialogs**: inputs and footer buttons are named (`rename-input`, `confirm-rename`, ...); alert dialogs (delete) take `key enter` / `key escape`; popup menus take the keyboard.
- **Performance**: `frames` summarises editor render+paint against the 16.66ms budget (CPU only, not GPU). Opening a huge note costs a one-time slow first frame; judge steady state on typing/scrolling. `watch paint 10` streams the paint trace; `consistent:false` flags a mismatched callout band. `memory` reports RSS and heap.
- **Add `.debug_name(..)` to every new interactive widget** (last builder call) so it can be driven by name; add a test through `open_app_with_debug_client`/`step` for new flows.
- Clean up: `quit` the app (it removes its socket); the vault copy is in `/tmp/jade-debug-vault-*`.
