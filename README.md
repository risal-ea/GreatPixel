# GreatPixel

AI-powered pixel art and sprite animation editor for games. Describe a sprite or an animation and watch an agent draw it live, pixel by pixel. Native Rust, GPU-rendered, for macOS, Windows and Linux.

## Features

- **AI agents:** built-in chat (Claude or any OpenAI-compatible model), plus a local MCP server for Claude Code, Claude Desktop and Cursor. Pause, approve or undo any agent edit.
- **Animate:** AI in-betweening, timeline, tags, onion skin, live preview
- **Tiles:** tilesets, tilemap layers, 3×3 terrain variants
- **Draw:** pencil, shapes, fill, selection, mirror, layers, palettes
- **Export:** sprite sheet + JSON (Aseprite format), GIF, MP4, Godot 4, Unity, Tiled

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

## License

[MIT](LICENSE)
