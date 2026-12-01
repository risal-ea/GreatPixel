# GreatPixel — AI-first Pixel Art & Animation App (native Rust)

## Context
GreatPixel is a new cross-platform app (empty folder `/Users/risal/Development/GreatPixel`) for pixel art and sprite animation for games. Decisions made so far:
- **Stack:** native **Rust + wgpu + egui**. It is GPU-rendered (Metal, DirectX 12 or Vulkan), and one renderer behaves the same on macOS, Windows and Linux. Chosen for top performance.
- **AI agents:** GreatPixel runs a **local MCP server**, so any MCP client (Claude Code, Claude Desktop, Cursor, local-model clients) can drive the editor. A **built-in chat panel** (bring your own key: Claude default, OpenAI-compatible/Ollama optional) uses the **same tool registry**.
- **Live view:** each agent has a named, colored **cursor**. Its changes **play back stroke by stroke** at a watchable speed. The user can **pause, resume or stop** it, use an optional **approve-each-change** mode, and **undo a whole agent session** in one step.
- **AI features:** an editing assistant and **AI in-betweening** (plus a non-AI tweening mode).
- **Export:** PNG sprite sheet + Aseprite-format JSON, GIF, MP4, Godot 4, Unity, Tiled tilesets/maps.

## Manual-first principle
GreatPixel is a full manual pixel art and animation editor first. AI is an optional layer on top.
- **Fully usable without AI:** with no API key and the MCP server off, every feature still works: drawing, animation, in-betweening (non-AI tween mode), tiles, and all exports. Settings → "AI features: off" hides the chat panel, the agent controls, and the AI options in dialogs.
- **Every agent tool also has a manual control:** each `gp-tools` tool has a matching menu item, shortcut, or **command palette** entry (Ctrl/Cmd+K). The AI never gets a capability the user lacks. Examples:
  - Replace color → palette swap dialog
  - Outline → Effects menu
  - Tag creation → timeline
  - Tileset variants → tile editor
  - In-betweening → "In-between…" dialog in Tween mode
- **Work alongside agents:** user strokes and agent edits interleave in the same frame loop. Layers the user locks are read-only to agents, and an agent tool call on a locked layer returns an error. **"Take over"** pauses the agent so the user can keep going by hand, and **Resume** hands control back.
- **Mixed history:** the undo history labels each entry as *You* or the agent session's name. Users can undo their own steps, one agent step, or a whole agent session.

## UI design (`gp-app`)
### Main window (default "Animate" workspace)
```
┌──────────────────────────────────────────────────────────────────────────────┐
│ ☰ File Edit Sprite Layer Frame Effects View Agents  │ ⌘K Search… │ ● MCP 2 ⏸ │  menu bar + command palette + agent status
├──┬───────────────────────────────────────────────────────────┬───────────────┤
│✏️│ ┌ Tool options: size 1 · pixel-perfect ☑ · mirror X ☐ ─┐ │ PREVIEW  1x 2x│
│🧽│ │                                                        │ │ ▶ walk  12fps │
│📏│ │                  CANVAS (wgpu)                         │ ├───────────────┤
│▭ │ │      zoom/pan, grid, onion skin, selection             │ │ PALETTE       │
│◯ │ │      🟣 "Claude Code" agent cursor + label             │ │ ■■■■■■■■ + ⚙  │
│🪣│ │      ghost preview when approve mode is on             │ │ FG ■  BG □    │
│💧│ │                                                        │ ├───────────────┤
│⬚ │ └────────────────────────────────────────────────────────┘ │ LAYERS        │
│✥ │  64×64 · x12 y30 · 800% · frame 3/8 · idx 5 #3a2b4c        │ 👁🔒 Body     │
├──┴───────────────────────────────────────────────────────────┤ 👁🔓 Arm      │
│ TIMELINE  ⏮ ◀ ▶ ⏭ 🔁  onion ◐  [walk][idle][attack] + tag    ├───────────────┤
│ Body  ■ ■ ■ ■ ■ ■ ■ ■                                        │ AI / AGENTS   │
│ Arm   ■ ■ □ ■ ■ ■ ■ ■   100ms each · drag to reorder         │ (tabbed)      │
└──────────────────────────────────────────────────────────────┴───────────────┘
```
- **Docking:** every panel is an `egui_dock` tab. It can be dragged, split, floated into its own OS window (useful with multiple monitors), or closed. The layout is saved per workspace.
- **Workspaces:** buttons at the top right switch between them.
  - **Draw:** large canvas, palette, layers.
  - **Animate:** adds the timeline and preview (the layout above).
  - **Tiles:** tileset panel, tile brush, map view.
  - **Export:** export dialog shown as a full panel, with a live sheet preview.
  - Users can save their own workspaces.
- **Left toolbar:** pencil, eraser, line, rect, ellipse, fill, eyedropper, select, move, plus a symmetry toggle. Tools have single-key shortcuts (B, E, L, U, G, I, M, V). Each tool's options appear in a strip above the canvas.
- **Status bar:** canvas size, cursor position, zoom, current frame, and the color index under the cursor.

### AI and agent UI (hidden when "AI features: off")
- **AI / Agents panel** (right side), with two tabs:
  - **Chat:** built-in assistant. Shows a provider/model picker, a "selection as context" chip, starter prompts, streamed replies with collapsible tool-call cards, and the token/cost for each run.
  - **Agents:** a card for each connected session showing its color, its name, its current action (e.g. "draw_grid · frame 3 · Arm"), and buttons for **Pause/Resume, Take over, Stop, Approve mode, Undo session**. The playback speed slider (Watch → 4x → Instant) is also here.
- **Canvas overlays:**
  - Each agent's cursor, with a name label, moves along its strokes.
  - In approve mode, a ghost preview appears with a floating **Accept (Enter) / Reject (Esc)** bar.
  - The frame and layer an agent is editing get a thin outline in that agent's color, in the timeline too.
- **Menu bar indicator:** `● MCP 2 ⏸` means the server is on with 2 agents connected, and the pause button pauses all of them. Clicking it opens the Agents tab.
- **Settings → Connect an agent:** server on/off toggle, the token (copy or regenerate), and copy-ready config snippets for Claude Code, Claude Desktop and Cursor.

### Dialogs
New sprite (size presets 16, 32, 48, 64, 128, plus a palette preset); In-between… (frame range, count, Tween/AI mode, motion hint, preview strip); Export (format tabs: Sheet, GIF, MP4, Godot, Unity, Tiled, each with a live preview); Palette swap; Resize/Scale canvas; Settings (general, shortcuts, AI providers and keys, MCP, theme).

### Look and feel
- Dark theme by default, plus a light theme and an accent color setting.
- Custom egui `Style`: compact 24px rows and 8px spacing.
- A crisp monospace font for numbers, and Inter for UI text (bundled).
- Icons drawn as pixel-art sprites (16×16, scaled ×2 on HiDPI) to match the app's identity. Lucide is a fallback for generic icons.
- Smooth 60fps+ canvas. UI animations kept minimal: panel fades and cursor easing only.
- Accessibility: every action is reachable from the keyboard via the command palette; adjustable UI scale (80–200%); colorblind-safe colors for agents and onion skin.

## Architecture
### Cargo workspace
```
GreatPixel/
  Cargo.toml                 # workspace
  crates/
    gp-core/     # document model, PixelBuffer, raster ops, history, palette, .gpx IO — no GUI, no async
    gp-render/   # wgpu: cel textures, GPU compositing, grid, checkerboard, onion skin, overlays (agent cursors, previews)
    gp-tools/    # THE editing API: tool registry (name, description, JSON schema via schemars, handler)
    gp-live/     # agent sessions, edit queue, stroke playback, pause/approve gates
    gp-mcp/      # MCP server (rmcp crate): exposes gp-tools as tools + resources + prompts
    gp-ai/       # built-in chat: Provider trait, Anthropic + OpenAI-compatible adapters, agent loop
    gp-inbetween/# algorithmic tweening + AI in-between orchestration
    gp-export/   # sheet+JSON, GIF, MP4 (ffmpeg), Godot .tres, Unity .meta/.anim, Tiled .tmj/.tsj/.tmx
    gp-app/      # eframe (wgpu backend) + egui + egui_dock UI, input tools, panels; binary `greatpixel`
```

### Key crates
`eframe`/`egui`/`egui-wgpu`, `wgpu`, `egui_dock`, `tokio`, `rmcp` (official MCP Rust SDK), `reqwest` + `eventsource-stream` (SSE), `serde`/`serde_json`/`schemars`, `image`, `gif`, `color_quant`, `zip`, `rfd` (file dialogs), `keyring` (OS keychain), `directories` + `toml` (settings), `thiserror`/`anyhow`, `tracing`.

### Threading and data flow (single-writer design)
- The **UI thread owns the `Document` and `History`**. All mutations, from the user's tools, MCP, or built-in chat, become `EditCommand`s.
- MCP and the AI agent run on a **tokio runtime**. A tool call is sent as `EditRequest { session_id, tool, args, reply: oneshot }` over a channel to `gp-live`.
- `gp-live` drives each request on the UI frame loop:
  1. Validate the arguments.
  2. If the session is paused, wait.
  3. If approve mode is on, show a ghost preview and wait for Accept or Reject.
  4. Apply the edit to the document at once, so the agent's next read is consistent.
  5. Queue the visual **reveal** (stroke playback).
  6. Reply when playback finishes, or immediately when speed is set to *Instant*.
- Result: ordering is deterministic and there are no locks on the document. Edits made while the user is drawing interleave per frame.
- **AgentSession** `{ id, name (from MCP clientInfo or "Chat"), color, state: Running|Paused|Stopped, approve_mode, history_txn }`. Each session has its own history transaction, so "Undo session" removes everything that agent did. **Stop** answers pending calls with an error ("stopped by user").

### Rendering (`gp-render`)
- Each cel is an RGBA8 texture. Only dirty rectangles are re-uploaded.
- A GPU composite pass handles layers (opacity and blend modes), then nearest-neighbor zoom to the viewport, the pixel grid, and a checkerboard.
- Onion skin is a tinted pass over neighboring frames.
- Overlay pass: agent cursors (sprite + name label), playback reveal masks, approval ghost previews, selection marquee.
- Integrated as an `egui_wgpu` paint callback inside the canvas panel.

## Core model (`gp-core`)
- `Sprite { width, height, color_mode: Rgba|Indexed, palette, layers, frames, cels: HashMap<(LayerId, FrameId), Cel>, tags, tilesets }`
- `Frame { id, duration_ms }`, `Layer { id, name, visible, locked, opacity, blend, kind: Pixel|Tilemap }`, `Cel { buffer: Arc<PixelBuffer>, x, y }` (linked cels share the `Arc`), `Tag { name, from, to, direction, repeat }`
- Raster ops: Bresenham line, ellipse, rect, flood fill (contiguous or global), pixel-perfect stroke, flip, rotate 90°, shift, outline, replace color.
- `History`: the command pattern with patch (dirty-rect before/after) storage and transactions, with an owner tag (user or session id).
- `.gpx` file: a zip holding `doc.json` and one PNG per cel. Round-trip tested.

## Shared tool registry (`gp-tools`)
One definition serves MCP, built-in chat, and tests. Each tool is a Rust fn with a `#[derive(Deserialize, JsonSchema)]` args struct.
- **Read:**
  - `get_document_info`: size, palette, layers, frames, tags, selection, active frame and layer.
  - `read_pixels(layer, frame, rect?)`: returns palette-indexed text rows.
  - `view_canvas(frame, layers?, scale)`: returns a PNG image (MCP image content), so models with vision can see the canvas.
- **Draw:** `set_pixels(points)`, `draw_grid(layer, frame, x, y, rows[])`, `draw_line/rect/ellipse`, `flood_fill`, `replace_color`, `transform_cel(flip|rotate|shift)`, `add_outline`
- **Structure:** `add_layer`, `add_frames`, `duplicate_frame`, `delete_frames`, `set_frame_duration`, `create_tag`, `set_palette`, `add_palette_color`
- **Animation:** `generate_inbetweens(from, to, count, mode, hint)`
- **Tiles:** `make_tileset_variants(base_tile)` (M5)
- **Pixel text encoding:** one character per pixel. `.` means transparent, `0-9a-zA-Z…` index into the palette, and a legend is included. A 64×64 sprite is about 4K characters. In RGBA mode a temporary auto-palette is used.
- **MCP resources:** `greatpixel://document`, `greatpixel://frame/{n}.png`
- **MCP prompts:** `walk_cycle`, `idle_bob`, `attack_swing`, `palette_swap`

## MCP server (`gp-mcp`)
- **Transport:**
  - Streamable HTTP bound to **127.0.0.1 only**, with a per-install bearer token (shown in Settings → "Connect an agent").
  - A **stdio bridge**, `greatpixel mcp`, which forwards to the running app (and starts it if it isn't running). MCP clients that only speak stdio use this.
- Settings shows ready-to-paste config: `claude mcp add greatpixel -- greatpixel mcp`, plus JSON snippets for Claude Desktop and Cursor.
- Each MCP connection becomes an AgentSession (name from `clientInfo`, auto-assigned color). The server can be toggled on or off and is off until the user enables it.

## Built-in chat (`gp-ai`)
- `trait Provider { async fn stream_turn(&self, req: TurnRequest, tx: Sender<TurnEvent>) -> Result<TurnOutcome> }`. Tool specs come from the `gp-tools` schemas.
- **Agent loop:**
  1. Stream text into the chat panel.
  2. Run all tool calls through `gp-live`; they play back on the canvas.
  3. Return every tool result in one message.
  4. Stop on end of turn, a `max_tokens` stop with an incomplete tool call, a refusal, Stop pressed, or 40 iterations.
- **Anthropic adapter:** Anthropic has no official Rust SDK, so this uses raw HTTP via `reqwest`:
  - `POST https://api.anthropic.com/v1/messages` with `stream: true`; headers `x-api-key` and `anthropic-version: 2026-10-21`; SSE parsed with `eventsource-stream`.
  - Model `claude-opus-5-5` by default (selectable). `thinking: {type:"adaptive"}`, `output_config.effort` set explicitly (default `medium`).
  - Tool choice is always `auto`. Tools use `eager_input_streaming: true`, and tool inputs are validated against the schema before running.
  - `fallbacks: "default"` with beta header `server-side-fallback-2026-07-01`. Refusals are handled through `stop_reason`.
  - Prompt caching: `cache_control` on a frozen system prompt and a deterministic tool list. No temperature/top_p (rejected by this API version).
- **OpenAI-compatible adapter:** `reqwest`, configurable `base_url` (OpenAI, OpenRouter, Ollama `/v1`, LM Studio). Tool and vision support is set per model in settings.
- API keys live in the OS keychain (`keyring`) and are never written to settings files.

## Milestones (each ends in a usable app)
1. **M1 Editor:**
   - Workspace scaffold, eframe+wgpu canvas (zoom, pan, grid), `egui_dock` layout with the Draw workspace, theme and style system, pixel icon set, status bar, Settings window, New sprite dialog.
   - Pencil, eraser, line, rect, ellipse, fill, eyedropper, select/move, X/Y symmetry, pixel-perfect strokes.
   - Palette (load .gpl/.hex), layers, undo/redo, `.gpx` save/open, PNG import.
   - Command palette (Ctrl/Cmd+K), rebindable shortcuts, Effects menu (outline, replace color, flip, rotate, shift).
2. **M2 Animation:** timeline (layers × frames, cels, linked cels), frame durations, tags, onion skin, playback preview window, frame operations, and the **manual In-between… dialog** (Tween mode: transform and pixel-cluster tweening, preview strip). The AI mode is added to this same dialog in M4.
3. **M3 Agents:** `gp-tools`, `gp-live` (cursors, playback, pause/stop/approve, undo session), `gp-mcp` (HTTP + stdio bridge). UI: Agents tab with session cards and speed slider, canvas cursor/ghost/Accept–Reject overlays, timeline agent outlines, the `● MCP` menu-bar indicator, and the "Connect an agent" settings page.
4. **M4 Built-in chat + in-betweening:**
   - `gp-ai` providers. UI: Chat tab (model picker, selection chip, starter prompts, tool-call cards, cost readout) and the AI providers settings page.
   - AI mode added to the In-between… dialog: keyframes as grids plus images → `draw_grid` on inserted frames → palette snap and orphan-pixel cleanup, with accept/regenerate. The Tween mode (built in M2) stays the default when no provider is set up.
5. **M5 Export & tiles:**
   - Sprite sheet (grid or MaxRects packing, padding, scale) + Aseprite-format JSON; GIF; MP4 via ffmpeg (found on PATH, or a bundled sidecar).
   - Godot 4 `SpriteFrames`/`TileSet` `.tres`; Unity PNG `.meta` (Multiple-sprite slices, stable GUIDs) + one `.anim` per tag.
   - Tilemap layers, tile brush, Tiled `.tmj`/`.tsj`/`.tmx`.
   - UI: Tiles and Export workspaces, Export dialog with format tabs and live previews.
6. **Later:** text-to-sprite via image-generation providers, `.aseprite` import, quantize-from-photo, plugins, multiple simultaneous agents.

## Verification
- `cargo test --workspace`:
  - Raster ops, history undo/redo, and `.gpx` round-trip.
  - Pixel text encoding round-trip.
  - Every tool handler against fixture documents.
  - Exporter golden files (sheet JSON, `.tres`, `.meta`, `.anim`, Tiled).
- **Manual parity:** a test checks that every registered `gp-tools` tool has a matching UI command id. Also a manual pass with AI turned off: draw, animate, tween, and export a walk cycle with no API key and the MCP server off.
- **`gp-live`:** headless tests for user strokes interleaved with agent edits, locked-layer rejection, Take over/Resume, and a session going through pause, approve, reject, stop and undo-session, using a fake frame clock.
- **`gp-ai`:** a scripted mock provider (tool calls, invalid input, truncated input, refusal, abort), plus a recorded-SSE replay test for the Anthropic stream parser.
- **MCP end-to-end:**
  - Run `cargo run -p gp-app`, enable the server, then `claude mcp add greatpixel -- greatpixel mcp`.
  - Ask Claude Code: "draw a 16×16 heart, then make a 4-frame idle bob".
  - Watch the cursor and playback, test pause/stop, then use "Undo session".
- **Engines:** an exported sheet plays its tags in Godot 4 AnimatedSprite2D and in Unity (sliced sprites + clips), and the Tiled export opens in Tiled.
- **UI:** `egui_kittest` snapshot tests for the main panels (dark and light) and the agent overlays. A manual check on each OS covers HiDPI scaling, floating panels in their own windows, and a saved and restored workspace layout.
- **CI:** GitHub Actions builds and tests on macos-latest, windows-latest and ubuntu-latest; `cargo clippy -D warnings`.
