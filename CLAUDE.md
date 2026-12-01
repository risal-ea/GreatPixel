# GreatPixel

Cross-platform (macOS / Windows / Linux) pixel art and sprite animation editor for games, written in Rust with a GPU UI (egui on wgpu). It is a full manual editor first. AI agents (local MCP server plus a built-in chat) are an optional layer on top. The full roadmap is in [docs/PLAN.md](docs/PLAN.md).

## Core principles (always follow)

Every change must follow these three rules. Review your diff against them before finishing.

1. **Clean architecture.** Dependencies point inward: `gp-app` (UI) → application layer (`actions`, `agents`, `gp-mcp`, `gp-live`, `gp-tools`) → domain (`gp-core`, `gp-inbetween`). The domain never knows about UI, async, files or the network. Views only render and emit `Cmd`s or call `Document`/`actions` APIs. Each module has one job; put new code in the layer it belongs to, not where it is convenient.
2. **Optimized code.** Never recompute per frame what can be cached: key caches on `Document::revision()` or an explicit key struct, and rebuild textures only when their inputs change. Avoid needless clones of pixel data and full-canvas scans in hot paths. Keep allocations out of inner loops. Pick the right data structure first.
3. **No duplicate code.** If logic or a UI pattern appears twice, extract it: a shared helper in `widgets.rs`/`textures.rs`, a table-driven `match`, a core function, or a trait. One source of truth for each concept: commands in `Cmd`, compositing in `composite_by`, errors in `AppError`, icons in `icons.rs`.

## Commands

```sh
cargo run                                              # launch the editor (binary: greatpixel)
cargo run --release -- path/to/file.gpx                # open a project (.gpx) or import a .png
cargo run -- --agents                                  # also start the local MCP agent server for this run
greatpixel mcp                                         # stdio MCP bridge (for `claude mcp add greatpixel -- greatpixel mcp`)
cargo test --workspace                                 # all unit tests
cargo clippy --workspace --all-targets -- -D warnings  # must be clean before committing
```

## Workspace layout

| Crate | Role | May depend on |
|---|---|---|
| `crates/gp-core` | Domain: `Sprite`/`Structure`, `PixelBuffer`, raster ops, transforms, compositing, animation playback, tilesets/tilemaps (`tiles.rs`), undo `History`, `.gpx` IO. No GUI, no async. | std, serde, image, zip |
| `crates/gp-inbetween` | Algorithmic tweening between keyframes (and AI orchestration in M4). | gp-core |
| `crates/gp-tools` | The one tool registry for every automated caller (MCP agents, built-in chat, tests): name, description, JSON schema from the args struct, handler. Pixel text encoding (`encode.rs`). | gp-core, gp-inbetween |
| `crates/gp-live` | Agent sessions: `Hub` (async side) and `Engine` (UI thread): queue, pause/stop, approve mode, stroke playback, undo-session. | gp-core, gp-tools |
| `crates/gp-mcp` | MCP server (rmcp): Streamable HTTP on 127.0.0.1 with a bearer token, plus the stdio bridge. | gp-live, gp-tools |
| `crates/gp-export` | Exports: sprite sheet (grid/packed) + Aseprite JSON, GIF, MP4 (pipes into ffmpeg), Godot 4 SpriteFrames/TileSet `.tres`, Unity `.meta` + `.anim`, Tiled `.tmj`/`.tmx` + `.tsj`/`.tsx`. Each format is a pure function returning `OutputFile`s; ids are derived from names (FNV) so re-exports keep engine references. | gp-core |
| `crates/gp-ai` | Built-in chat: provider-neutral messages, Claude adapter (raw HTTP + SSE, Messages API `2026-10-21`), OpenAI-compatible adapter, agent loop, pricing, OS-keychain API keys. Tool calls go through `gp-live`, so chat edits behave exactly like MCP agents. | gp-live, gp-tools |
| `crates/gp-app` | The egui/eframe application. | everything above |

Planned crate (see plan): `gp-render` (GPU compositing).

### Tiles model
- A `Tileset` lives in `Structure.tilesets`; its tile pixels are ordinary blocks in `Sprite.cel_data`.
- A tilemap layer (`LayerKind::Tilemap`) has cels that are `TileGrid`s in `Sprite.tile_data`.
- Tile edits are `Change::Tiles` patches. Painting pixels on a tilemap layer is an error.
- New frames link tilemap cels from the neighbouring frame; duplicated frames copy them.
- Always render layers through `Sprite::layer_image` / `layer_pixel`, so tilemaps show everywhere.

### Inside `gp-app`
- `commands.rs`: `Cmd` lists **every** user action, with its label and default shortcut. Menus, shortcuts and the command palette all dispatch `Cmd`s.
- `state.rs`: `EditorState` (tool, colors, view, selection, playback). `apply_view_cmd` handles commands that only touch this state.
- `actions.rs`: the application layer. It runs `Cmd`s that change the document, with no widgets and no file dialogs, so it is unit-testable and reusable by agents.
- `files.rs`: file dialogs and disk IO.
- `agents.rs`: owns the `gp-live` engine, the MCP server and the chat, and turns their state into plain overlay data (`Overlay`) for views. `agents_panel.rs` is the Agents tab and the "Connect an agent" settings.
- `tiles_panel.rs`: the Tiles tab (tileset picker, tile thumbnails). The tile brush lives in `canvas.rs` (`handle_tile_input`).
- `export_panel.rs`: the Export tab (format, scope, options, live sheet preview); `files::export` writes the files.
- `chat.rs` (application layer: conversation, background job, provider from settings) and `chat_panel.rs` (view + AI provider settings).
- `app.rs`: the shell only. It routes `Cmd`s (`actions::apply` first, then app-level commands), draws the chrome, and owns dialogs.
- `dialogs.rs`, `canvas.rs`, `timeline.rs`, `preview.rs`, `panels.rs`, `dock.rs`: views.
- `icons.rs`: pixel-art icons authored as 16×16 character grids. Use these, never emoji or font glyphs: egui 0.37's bundled fonts lack most symbols, which render as empty boxes.

## Rules

1. **Follow the core principles above** (clean architecture, optimized code, no duplication).
2. **Every edit goes through `Document`**, so it is undoable and attributed to an `Owner` (`User` or `Agent(id)`). One user gesture is one undo entry: wrap multi-step edits in `doc.begin(owner, label)` / `doc.commit()`.
3. **Manual-first parity.** Anything an AI agent can do must also have a `Cmd` (menu item, shortcut or palette entry). Agents never get a capability the user lacks.
4. **Errors:** use `AppError` (with `From` impls) and `?`; handlers return `Outcome = Result<Option<status msg>, AppError>`. No `map_err(|e| e.to_string())` chains.
5. **Tests:** new `gp-core` / `gp-inbetween` logic and new `actions` need unit tests. Keep clippy clean with `-D warnings`.
6. **Locked layers** reject edits from users and agents (`EditError::LayerLocked`).
7. **New agent tool?** Add it in `gp-tools/src/tools.rs` (one definition: MCP and chat pick it up automatically), and give it a manual equivalent in the parity table in `gp-app/src/agents.rs` tests.
8. **Use absolute paths in shell commands** that write files. Workspace crates sit side by side, so a relative path written from the wrong crate silently lands in the wrong place.

## egui 0.37 / egui_dock 0.22 API notes (differs from older examples online)
- `eframe::App` implements `fn ui(&mut self, ui: &mut egui::Ui, frame)`, not `update(ctx)`.
- Panels: `egui::Panel::top/bottom/left/right(id).show(ui, …)`; `egui::CentralPanel::default().show(ui, …)`.
- `egui::Id::new` is deprecated: use `egui::Id::unique(…)`. `TabViewer` requires `fn id(&mut self, tab) -> Id`.
- Menus: `egui::MenuBar::new().ui(ui, …)`, `ui.menu_button`, `ui.menu_image_button`, `ui.close()`.
- Images: `egui::Image::from_texture((tex_id, size))`, `Button::image`, `Button::image_and_text`.
- The bundled fonts lack many symbols (→ ≈ ● ⌘ ⏵ …): they render as empty boxes. Use ASCII (`>`, `~`), pixel icons (`icons.rs`) or drawn shapes (`widgets::status_dot`).
- Adding a panel to the default layouts? Bump `dock::LAYOUT_VERSION` so saved layouts are replaced once.

## Claude API notes (gp-ai)
- No official Rust SDK: raw HTTP. Headers `x-api-key`, `anthropic-version: 2026-10-21`, `anthropic-beta: server-side-fallback-2026-07-01` (not for Haiku). Default model `claude-opus-5-5`, `thinking: {type: "adaptive"}`, `output_config.effort` set explicitly. No `temperature`/`top_p`, no forced `tool_choice`, no prefill.
- Tools use `eager_input_streaming: true`, so tool input can be invalid JSON: it's marked (`INVALID_JSON_KEY`) and answered with an `INVALID_JSON` error result, never executed. Never run tools from a turn that stopped on `refusal` or `max_tokens`.
- Replay non-text blocks (thinking, fallback) verbatim (`Block::Opaque`). After a mid-stream fallback, drop everything but text before the last `fallback` block.

## rmcp 3.12 notes
- `ServerHandler` methods are implemented as `async fn`. Tool errors the model should read go back as `Ok(CallToolResult::error(..).into())`, not `Err`.
- `ClientInfo` is deprecated; use `ClientConfig`. The HTTP client's `auth_header(token)` adds `Bearer` itself.
- `StreamableHttpService::new(factory, Arc::new(LocalSessionManager::default()), config)` is a tower service; mount it with axum `nest_service("/mcp", …)`.

## Commits
Branch per milestone (`m1-editor`, `m2-animation`, …). Run tests and clippy before committing.
