# GreatPixel

Cross-platform (macOS / Windows / Linux) pixel art and sprite animation editor for games, written in Rust with a GPU UI (egui on wgpu). It is a full manual editor first. AI agents (local MCP server plus a built-in chat) are an optional layer on top. The full roadmap is in [docs/PLAN.md](docs/PLAN.md).

## Commands

```sh
cargo run                                              # launch the editor (binary: greatpixel)
cargo run --release -- path/to/file.gpx                # open a project (.gpx) or import a .png
cargo test --workspace                                 # all unit tests
cargo clippy --workspace --all-targets -- -D warnings  # must be clean before committing
```

## Workspace layout

| Crate | Role | May depend on |
|---|---|---|
| `crates/gp-core` | Domain: `Sprite`/`Structure`, `PixelBuffer`, raster ops, transforms, compositing, animation playback, undo `History`, `.gpx` IO. No GUI, no async. | std, serde, image, zip |
| `crates/gp-inbetween` | Algorithmic tweening between keyframes (and AI orchestration in M4). | gp-core |
| `crates/gp-app` | The egui/eframe application. | everything above |

Planned crates (see plan): `gp-render` (GPU compositing), `gp-tools` (shared tool registry), `gp-live` (agent sessions), `gp-mcp`, `gp-ai`, `gp-export`.

### Inside `gp-app`
- `commands.rs`: `Cmd` lists **every** user action, with its label and default shortcut. Menus, shortcuts and the command palette all dispatch `Cmd`s.
- `state.rs`: `EditorState` (tool, colors, view, selection, playback). `apply_view_cmd` handles commands that only touch this state.
- `actions.rs`: the application layer. It runs `Cmd`s that change the document, with no widgets and no file dialogs, so it is unit-testable and reusable by agents.
- `files.rs`: file dialogs and disk IO.
- `app.rs`: the shell only. It routes `Cmd`s (`actions::apply` first, then app-level commands), draws the chrome, and owns dialogs.
- `dialogs.rs`, `canvas.rs`, `timeline.rs`, `preview.rs`, `panels.rs`, `dock.rs`: views.
- `icons.rs`: pixel-art icons authored as 16×16 character grids. Use these, never emoji or font glyphs: egui 0.37's bundled fonts lack most symbols, which render as empty boxes.

## Rules

1. **Clean architecture, no duplication.** Domain logic goes in `gp-core`. Views must not mutate documents except through `Document` methods or `actions`. If a pattern appears twice, extract it (table-driven matches, shared helpers). Don't recompute per frame what can be cached (key caches on `Document::revision()`).
2. **Every edit goes through `Document`**, so it is undoable and attributed to an `Owner` (`User` or `Agent(id)`). One user gesture is one undo entry: wrap multi-step edits in `doc.begin(owner, label)` / `doc.commit()`.
3. **Manual-first parity.** Anything an AI agent can do must also have a `Cmd` (menu item, shortcut or palette entry). Agents never get a capability the user lacks.
4. **Errors:** use `AppError` (with `From` impls) and `?`; handlers return `Outcome = Result<Option<status msg>, AppError>`. No `map_err(|e| e.to_string())` chains.
5. **Tests:** new `gp-core` / `gp-inbetween` logic and new `actions` need unit tests. Keep clippy clean with `-D warnings`.
6. **Locked layers** reject edits from users and agents (`EditError::LayerLocked`).

## egui 0.37 / egui_dock 0.22 API notes (differs from older examples online)
- `eframe::App` implements `fn ui(&mut self, ui: &mut egui::Ui, frame)`, not `update(ctx)`.
- Panels: `egui::Panel::top/bottom/left/right(id).show(ui, …)`; `egui::CentralPanel::default().show(ui, …)`.
- `egui::Id::new` is deprecated: use `egui::Id::unique(…)`. `TabViewer` requires `fn id(&mut self, tab) -> Id`.
- Menus: `egui::MenuBar::new().ui(ui, …)`, `ui.menu_button`, `ui.menu_image_button`, `ui.close()`.
- Images: `egui::Image::from_texture((tex_id, size))`, `Button::image`, `Button::image_and_text`.

## Commits
Branch per milestone (`m1-editor`, `m2-animation`, …). Run tests and clippy before committing.
