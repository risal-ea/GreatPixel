//! Every user action is a `Cmd`. Menus, shortcuts and the command palette all dispatch through
//! here, so each feature (including those agents can use) has a manual entry point.

use crate::{dock::Workspace, state::Tool};
use egui::{Key, KeyboardShortcut, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cmd {
    NewSprite,
    Open,
    Save,
    SaveAs,
    ImportPng,
    ExportPng,
    Undo,
    Redo,
    SelectAll,
    Deselect,
    ClearSelection,
    Tool(Tool),
    SwapColors,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    Zoom100,
    ToggleGrid,
    ToggleMirrorX,
    ToggleMirrorY,
    TogglePixelPerfect,
    BrushBigger,
    BrushSmaller,
    AddLayer,
    DuplicateLayer,
    DeleteLayer,
    LayerUp,
    LayerDown,
    FlipH,
    FlipV,
    Rotate90Cw,
    Rotate90Ccw,
    Rotate180,
    ShiftLeft,
    ShiftRight,
    ShiftUp,
    ShiftDown,
    Outline,
    RemoveStrayPixels,
    ReplaceColor,
    AddFgToPalette,
    ResetPalette,
    LoadPalette,
    SavePalette,
    NewFrame,
    DuplicateFrame,
    DeleteFrame,
    PrevFrame,
    NextFrame,
    FirstFrame,
    LastFrame,
    MoveFrameLeft,
    MoveFrameRight,
    PlayPause,
    ToggleLoop,
    ToggleOnion,
    LinkCelToPrevious,
    ClearCel,
    NewTag,
    InBetween,
    Workspace(Workspace),
    Export,
    NewTileset,
    AddTilesFromSelection,
    UpdateTileFromSelection,
    MakeTileVariants,
    NewTilemapLayer,
    ShowTiles,
    RenameLayer,
    ShowAgents,
    ShowChat,
    NewChat,
    ToggleAgentServer,
    PauseAllAgents,
    ResumeAllAgents,
    AcceptAgentEdit,
    RejectAgentEdit,
    CommandPalette,
    Settings,
    ToggleTheme,
}

impl Cmd {
    pub fn all() -> Vec<Cmd> {
        use Cmd::*;
        let mut v = vec![
            NewSprite, Open, Save, SaveAs, ImportPng, ExportPng, Undo, Redo, SelectAll, Deselect, ClearSelection,
            SwapColors, ZoomIn, ZoomOut, ZoomFit, Zoom100, ToggleGrid, ToggleMirrorX, ToggleMirrorY, TogglePixelPerfect,
            BrushBigger, BrushSmaller, AddLayer, DuplicateLayer, DeleteLayer, LayerUp, LayerDown, FlipH, FlipV, Rotate90Cw,
            Rotate90Ccw, Rotate180, ShiftLeft, ShiftRight, ShiftUp, ShiftDown, Outline, RemoveStrayPixels, ReplaceColor, AddFgToPalette,
            ResetPalette, LoadPalette, SavePalette, NewFrame, DuplicateFrame, DeleteFrame, PrevFrame, NextFrame, FirstFrame,
            LastFrame, MoveFrameLeft, MoveFrameRight, PlayPause, ToggleLoop, ToggleOnion, LinkCelToPrevious, ClearCel, NewTag,
            InBetween, Export, NewTileset, AddTilesFromSelection, UpdateTileFromSelection, MakeTileVariants, NewTilemapLayer, ShowTiles, RenameLayer, ShowAgents, ShowChat, NewChat, ToggleAgentServer, PauseAllAgents, ResumeAllAgents,
            AcceptAgentEdit, RejectAgentEdit, CommandPalette, Settings, ToggleTheme,
        ];
        v.extend(crate::state::Tool::ALL.iter().map(|&t| Cmd::Tool(t)));
        v.extend(crate::dock::Workspace::ALL.iter().map(|&w| Cmd::Workspace(w)));
        v
    }

    pub fn label(self) -> String {
        use Cmd::*;
        match self {
            NewSprite => "New Sprite…".into(),
            Open => "Open…".into(),
            Save => "Save".into(),
            SaveAs => "Save As…".into(),
            ImportPng => "Import PNG…".into(),
            ExportPng => "Export Frame as PNG…".into(),
            Undo => "Undo".into(),
            Redo => "Redo".into(),
            SelectAll => "Select All".into(),
            Deselect => "Deselect".into(),
            ClearSelection => "Delete Selected Pixels".into(),
            Tool(t) => format!("Tool: {}", t.name()),
            SwapColors => "Swap Foreground/Background".into(),
            ZoomIn => "Zoom In".into(),
            ZoomOut => "Zoom Out".into(),
            ZoomFit => "Zoom to Fit".into(),
            Zoom100 => "Actual Size".into(),
            ToggleGrid => "Toggle Pixel Grid".into(),
            ToggleMirrorX => "Toggle Mirror X".into(),
            ToggleMirrorY => "Toggle Mirror Y".into(),
            TogglePixelPerfect => "Toggle Pixel-Perfect".into(),
            BrushBigger => "Brush Size +1".into(),
            BrushSmaller => "Brush Size −1".into(),
            AddLayer => "New Layer".into(),
            DuplicateLayer => "Duplicate Layer".into(),
            DeleteLayer => "Delete Layer".into(),
            LayerUp => "Move Layer Up".into(),
            LayerDown => "Move Layer Down".into(),
            FlipH => "Flip Horizontal".into(),
            FlipV => "Flip Vertical".into(),
            Rotate90Cw => "Rotate 90° CW".into(),
            Rotate90Ccw => "Rotate 90° CCW".into(),
            Rotate180 => "Rotate 180°".into(),
            ShiftLeft => "Shift Left 1px (wrap)".into(),
            ShiftRight => "Shift Right 1px (wrap)".into(),
            ShiftUp => "Shift Up 1px (wrap)".into(),
            ShiftDown => "Shift Down 1px (wrap)".into(),
            Outline => "Add Outline (FG color)".into(),
            RemoveStrayPixels => "Remove Stray Pixels".into(),
            ReplaceColor => "Replace Color…".into(),
            AddFgToPalette => "Add Foreground Color to Palette".into(),
            ResetPalette => "Reset to Default Palette".into(),
            LoadPalette => "Load Palette…".into(),
            SavePalette => "Save Palette…".into(),
            NewFrame => "New Empty Frame".into(),
            DuplicateFrame => "Duplicate Frame".into(),
            DeleteFrame => "Delete Frame".into(),
            PrevFrame => "Previous Frame".into(),
            NextFrame => "Next Frame".into(),
            FirstFrame => "First Frame".into(),
            LastFrame => "Last Frame".into(),
            MoveFrameLeft => "Move Frame Left".into(),
            MoveFrameRight => "Move Frame Right".into(),
            PlayPause => "Play / Pause".into(),
            ToggleLoop => "Toggle Loop Playback".into(),
            ToggleOnion => "Toggle Onion Skin".into(),
            LinkCelToPrevious => "Link Cel to Previous Frame".into(),
            ClearCel => "Clear Cel".into(),
            NewTag => "New Tag from Selected Frames".into(),
            InBetween => "In-between…".into(),
            Workspace(w) => format!("Workspace: {}", w.name()),
            Export => "Export…".into(),
            NewTileset => "New Tileset…".into(),
            AddTilesFromSelection => "Add Tiles from Selection".into(),
            UpdateTileFromSelection => "Update Selected Tile from Selection".into(),
            MakeTileVariants => "Make Edge Variants of Selected Tile (FG color)".into(),
            NewTilemapLayer => "New Tilemap Layer".into(),
            ShowTiles => "Show Tiles Panel".into(),
            RenameLayer => "Rename Layer…".into(),
            ShowAgents => "Show Agents Panel".into(),
            ShowChat => "Show AI Chat".into(),
            NewChat => "New AI Chat".into(),
            ToggleAgentServer => "Toggle Agent Server (MCP)".into(),
            PauseAllAgents => "Pause All Agents".into(),
            ResumeAllAgents => "Resume All Agents".into(),
            AcceptAgentEdit => "Accept Agent Edit".into(),
            RejectAgentEdit => "Reject Agent Edit".into(),
            CommandPalette => "Command Palette…".into(),
            Settings => "Settings…".into(),
            ToggleTheme => "Toggle Dark/Light Theme".into(),
        }
    }

    pub fn shortcut(self) -> Option<KeyboardShortcut> {
        use Cmd::*;
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let none = Modifiers::NONE;
        let sc = |m, k| Some(KeyboardShortcut::new(m, k));
        match self {
            NewSprite => sc(cmd, Key::N),
            Open => sc(cmd, Key::O),
            Save => sc(cmd, Key::S),
            SaveAs => sc(cmd_shift, Key::S),
            Undo => sc(cmd, Key::Z),
            Redo => sc(cmd_shift, Key::Z),
            SelectAll => sc(cmd, Key::A),
            Deselect => sc(cmd, Key::D),
            ClearSelection => sc(none, Key::Delete),
            Tool(t) => sc(none, t.key()),
            SwapColors => sc(none, Key::X),
            ZoomIn => sc(none, Key::Plus),
            ZoomOut => sc(none, Key::Minus),
            ZoomFit => sc(none, Key::Num0),
            Zoom100 => sc(none, Key::Num1),
            ToggleGrid => sc(cmd, Key::Quote),
            BrushBigger => sc(none, Key::CloseBracket),
            BrushSmaller => sc(none, Key::OpenBracket),
            AddLayer => sc(cmd_shift, Key::N),
            FlipH => sc(Modifiers::SHIFT, Key::H),
            FlipV => sc(Modifiers::SHIFT, Key::V),
            NewFrame => sc(Modifiers::ALT, Key::N),
            DuplicateFrame => sc(Modifiers::ALT, Key::D),
            PrevFrame => sc(none, Key::Comma),
            NextFrame => sc(none, Key::Period),
            FirstFrame => sc(none, Key::Home),
            LastFrame => sc(none, Key::End),
            PlayPause => sc(none, Key::Enter),
            ToggleOnion => sc(Modifiers::SHIFT, Key::O),
            InBetween => sc(cmd_shift, Key::I),
            Workspace(w) => sc(cmd, [Key::Num1, Key::Num2, Key::Num3, Key::Num4][w as usize]),
            Export => sc(cmd_shift, Key::E),
            RenameLayer => sc(none, Key::F2),
            PauseAllAgents => sc(cmd_shift, Key::P),
            ShowChat => sc(cmd_shift, Key::L),
            CommandPalette => sc(cmd, Key::K),
            Settings => sc(cmd, Key::Comma),
            _ => None,
        }
    }

    /// Shortcuts without Cmd/Ctrl would type characters, so they must not fire inside text fields.
    pub fn is_bare_key(self) -> bool {
        self.shortcut().is_some_and(|s| !s.modifiers.command && !s.modifiers.ctrl)
    }

    pub fn shortcut_text(self, ctx: &egui::Context) -> String {
        self.shortcut().map(|s| ctx.format_shortcut(&s)).unwrap_or_default()
    }
}

/// Subsequence fuzzy match score (higher is better); `None` when not all query chars appear in order.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut qi, mut score, mut last) = (0, 0i32, None::<usize>);
    for (ti, &c) in t.iter().enumerate() {
        if qi < q.len() && c == q[qi] {
            score += match last {
                Some(l) if l + 1 == ti => 5,
                _ if ti == 0 || t[ti - 1] == ' ' => 4,
                _ => 1,
            };
            last = Some(ti);
            qi += 1;
        }
    }
    (qi == q.len()).then_some(score - t.len() as i32 / 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_prefers_word_starts() {
        assert!(fuzzy_score("fh", "Flip Horizontal").unwrap() > fuzzy_score("fh", "Shift Left 1px (wrap)").unwrap_or(-99));
        assert!(fuzzy_score("zzz", "Undo").is_none());
    }

    #[test]
    fn every_command_has_a_label_and_unique_shortcut() {
        let mut seen = std::collections::HashSet::new();
        for c in Cmd::all() {
            assert!(!c.label().is_empty());
            if let Some(s) = c.shortcut() {
                assert!(seen.insert((s.modifiers.command, s.modifiers.shift, s.modifiers.alt, s.logical_key)), "duplicate shortcut for {c:?}");
            }
        }
    }
}
