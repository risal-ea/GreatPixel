# GreatPixel

Pixel art and sprite animation editor for games. Native Rust, GPU-rendered, for macOS, Windows and Linux.

Works fully by hand. AI agents are optional, and you watch them draw live.

## Features

- **Draw:** pencil, shapes, fill, select/move, mirror, pixel-perfect strokes, layers, palettes
- **Animate:** timeline, tags, onion skin, preview, in-betweening (algorithmic or AI)
- **Tiles:** tilesets, tilemap layers, tile brush, 3×3 terrain variants
- **Export:** sprite sheet + JSON (Aseprite format), GIF, MP4, Godot 4, Unity, Tiled
- **AI:** built-in chat (Claude or any OpenAI-compatible model) and a local MCP server for Claude Code, Claude Desktop and Cursor. Every agent edit can be paused, approved or undone.

## Run

Requires [Rust](https://rustup.rs).

```sh
cargo run --release
```

MP4 export needs `ffmpeg` on your PATH.

## Connect an agent

Turn on the agent server in **Settings → Agents**, then:

```sh
claude mcp add greatpixel -- /path/to/greatpixel mcp
```

## Develop

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Architecture and conventions: [CLAUDE.md](CLAUDE.md). Roadmap: [docs/PLAN.md](docs/PLAN.md).
