//! Editor UI state that is not part of the document (tools, colors, view, selection).

use crate::commands::Cmd;
use gp_core::{Document, LayerId, Rect, Rgba};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tool {
    Pencil,
    Eraser,
    Line,
    Rect,
    Ellipse,
    Fill,
    Eyedropper,
    Select,
    Move,
}

impl Tool {
    pub const ALL: [Tool; 9] =
        [Tool::Pencil, Tool::Eraser, Tool::Line, Tool::Rect, Tool::Ellipse, Tool::Fill, Tool::Eyedropper, Tool::Select, Tool::Move];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Pencil => "Pencil",
            Tool::Eraser => "Eraser",
            Tool::Line => "Line",
            Tool::Rect => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Fill => "Fill",
            Tool::Eyedropper => "Eyedropper",
            Tool::Select => "Select",
            Tool::Move => "Move",
        }
    }

    pub fn key(self) -> egui::Key {
        use egui::Key;
        match self {
            Tool::Pencil => Key::B,
            Tool::Eraser => Key::E,
            Tool::Line => Key::L,
            Tool::Rect => Key::U,
            Tool::Ellipse => Key::O,
            Tool::Fill => Key::G,
            Tool::Eyedropper => Key::I,
            Tool::Select => Key::M,
            Tool::Move => Key::V,
        }
    }

    /// Tools that paint with a brush footprint and honor mirror symmetry.
    pub fn is_brush(self) -> bool {
        matches!(self, Tool::Pencil | Tool::Eraser | Tool::Line | Tool::Rect | Tool::Ellipse)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolOptions {
    pub brush_size: u32,
    pub pixel_perfect: bool,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub fill_contiguous: bool,
    pub shape_filled: bool,
    /// Eyedropper samples all visible layers instead of the active layer.
    pub sample_merged: bool,
}

impl Default for ToolOptions {
    fn default() -> Self {
        Self {
            brush_size: 1,
            pixel_perfect: true,
            mirror_x: false,
            mirror_y: false,
            fill_contiguous: true,
            shape_filled: false,
            sample_merged: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct View {
    /// Screen points per sprite pixel.
    pub zoom: f32,
    /// Offset of the sprite center from the canvas center, in screen points.
    pub pan: egui::Vec2,
    pub show_grid: bool,
    /// Set when the canvas should re-fit on the next frame (new/opened document).
    pub fit_pending: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 8.0, pan: egui::Vec2::ZERO, show_grid: true, fit_pending: true }
    }
}

pub const ZOOM_STEPS: [f32; 14] = [0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0, 96.0];

impl View {
    pub fn zoom_step(&mut self, dir: i32) {
        let i = ZOOM_STEPS.iter().position(|&z| z >= self.zoom - 0.01).unwrap_or(ZOOM_STEPS.len() - 1) as i32;
        let next = (i + dir).clamp(0, ZOOM_STEPS.len() as i32 - 1) as usize;
        self.zoom = ZOOM_STEPS[next];
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Onion {
    pub enabled: bool,
    pub before: u8,
    pub after: u8,
    /// Opacity of the nearest onion frame; farther frames fade out.
    pub opacity: f32,
}

impl Default for Onion {
    fn default() -> Self {
        Self { enabled: false, before: 1, after: 1, opacity: 0.35 }
    }
}

#[derive(Default)]
pub struct Playback {
    pub playing: bool,
    pub looping: bool,
    pub player: gp_core::anim::Player,
}

pub struct EditorState {
    pub tool: Tool,
    pub options: ToolOptions,
    pub fg: Rgba,
    pub bg: Rgba,
    pub active_layer: LayerId,
    pub active_frame: usize,
    pub selection: Option<Rect>,
    /// Inclusive frame range picked in the timeline (Shift+click), used by tags and in-betweening.
    pub frame_range: Option<(usize, usize)>,
    /// Name of the tag that playback and the preview loop over (`None` = all frames).
    pub active_tag: Option<String>,
    pub onion: Onion,
    pub playback: Playback,
    /// Frame an agent is working on, with its color (timeline highlight).
    pub agent_marker: Option<(usize, [u8; 3])>,
    /// Tileset shown in the Tiles panel and the tile the brush places.
    pub tileset: Option<gp_core::TilesetId>,
    pub tile: u32,
    pub view: View,
    /// Pixel under the pointer, for the status bar.
    pub hover_px: Option<(i32, i32)>,
    pub status: Option<(String, f64)>,
}

impl EditorState {
    pub fn new(active_layer: LayerId) -> Self {
        Self {
            tool: Tool::Pencil,
            options: ToolOptions::default(),
            fg: Rgba::from_hex("#1a1423").unwrap(),
            bg: Rgba::TRANSPARENT,
            active_layer,
            active_frame: 0,
            selection: None,
            frame_range: None,
            active_tag: None,
            onion: Onion::default(),
            playback: Playback { looping: true, ..Default::default() },
            agent_marker: None,
            tileset: None,
            tile: 0,
            view: View::default(),
            hover_px: None,
            status: None,
        }
    }

    /// Handles commands that only change tools, colors or the view. Returns false if `cmd` is not one of them.
    pub fn apply_view_cmd(&mut self, cmd: Cmd) -> bool {
        let o = &mut self.options;
        match cmd {
            Cmd::Tool(t) => self.tool = t,
            Cmd::SwapColors => std::mem::swap(&mut self.fg, &mut self.bg),
            Cmd::Deselect => self.selection = None,
            Cmd::ZoomIn => self.view.zoom_step(1),
            Cmd::ZoomOut => self.view.zoom_step(-1),
            Cmd::ZoomFit => self.view.fit_pending = true,
            Cmd::Zoom100 => {
                self.view.zoom = 1.0;
                self.view.pan = egui::Vec2::ZERO;
            }
            Cmd::ToggleGrid => toggle(&mut self.view.show_grid),
            Cmd::ToggleMirrorX => toggle(&mut o.mirror_x),
            Cmd::ToggleMirrorY => toggle(&mut o.mirror_y),
            Cmd::TogglePixelPerfect => toggle(&mut o.pixel_perfect),
            Cmd::BrushBigger => o.brush_size = (o.brush_size + 1).min(MAX_BRUSH),
            Cmd::BrushSmaller => o.brush_size = o.brush_size.saturating_sub(1).max(1),
            Cmd::ToggleOnion => toggle(&mut self.onion.enabled),
            Cmd::ToggleLoop => toggle(&mut self.playback.looping),
            _ => return false,
        }
        true
    }

    /// Keeps the active layer/frame/range/tag valid after undo or deletions.
    pub fn clamp_to(&mut self, doc: &Document) {
        let s = doc.structure();
        if s.layer(self.active_layer).is_none() {
            self.active_layer = s.layers.last().expect("a sprite always has a layer").id;
        }
        let last = s.frames.len() - 1;
        self.active_frame = self.active_frame.min(last);
        self.frame_range = self.frame_range.filter(|&(_, b)| b <= last);
        if self.active_tag.as_ref().is_some_and(|n| !s.tags.iter().any(|t| &t.name == n)) {
            self.active_tag = None;
        }
        if self.tileset.is_none_or(|t| s.tileset(t).is_none()) {
            self.tileset = s.tilesets.first().map(|t| t.id);
        }
    }

    /// Frames the play button and preview loop over: the active tag, else every frame.
    pub fn play_sequence(&self, doc: &Document) -> Vec<usize> {
        let s = doc.structure();
        let tag = self.active_tag.as_ref().and_then(|n| s.tags.iter().find(|t| &t.name == n));
        gp_core::anim::sequence(tag, s.frames.len())
    }

    /// The selected frame range, or just the active frame.
    pub fn range_or_active(&self) -> (usize, usize) {
        self.frame_range.unwrap_or((self.active_frame, self.active_frame))
    }

    pub fn set_frame(&mut self, index: usize) {
        self.active_frame = index;
        self.frame_range = None;
    }

    /// Starts playback from the active frame (or the sequence start if it is outside the tag).
    pub fn toggle_play(&mut self, doc: &Document) {
        let seq = self.play_sequence(doc);
        let pb = &mut self.playback;
        pb.playing = !pb.playing;
        if pb.playing {
            pb.player = gp_core::anim::Player::default();
            pb.player.seek(self.active_frame, &seq);
        }
    }

    /// Advances playback by `dt` seconds; returns true while playing (caller keeps repainting).
    pub fn tick(&mut self, doc: &Document, dt: f32) -> bool {
        if !self.playback.playing {
            return false;
        }
        let seq = self.play_sequence(doc);
        let pb = &mut self.playback;
        pb.playing = pb.player.advance(dt as f64 * 1000.0, &seq, &doc.structure().frames, pb.looping);
        if let Some(f) = pb.player.current(&seq) {
            self.active_frame = f;
        }
        pb.playing
    }

    /// Resets per-document state when a new document is loaded.
    pub fn reset_for(&mut self, doc: &Document) {
        self.active_layer = doc.structure().layers.last().expect("a sprite always has a layer").id;
        self.active_frame = 0;
        self.selection = None;
        self.view.fit_pending = true;
    }
}

pub const MAX_BRUSH: u32 = 64;

fn toggle(b: &mut bool) {
    *b = !*b;
}
