//! App shell: owns the document and UI pieces, routes commands to the right layer, draws chrome.

use crate::{
    actions,
    canvas::Canvas,
    commands::{Cmd, fuzzy_score},
    dialogs::{self, Choice, Discard},
    dock::{Tab, Viewer, Workspace},
    error::Outcome,
    files,
    icons::{Icon, Icons},
    panels,
    preview::Preview,
    state::{EditorState, Onion, Tool, ToolOptions},
    theme::{Appearance, ThemeKind},
    timeline::Timeline,
    widgets::{menu_item, menu_items},
};
use egui::{Key, Modifiers, RichText};
use egui_dock::{DockArea, DockState};
use gp_core::{Document, Owner, Rgba, transform};
use std::path::PathBuf;

const KEY_APPEARANCE: &str = "appearance";
const KEY_TOOL_OPTIONS: &str = "tool_options";
const KEY_ONION: &str = "onion";
const KEY_WORKSPACE: &str = "workspace";
const STATUS_SECONDS: f64 = 4.0;
/// Longest frame step fed to playback, so a stall doesn't skip many frames at once.
const MAX_TICK_SECONDS: f32 = 0.1;

enum Dialog {
    None,
    NewSprite { w: u32, h: u32 },
    ReplaceColor { from: Rgba, to: Rgba },
    Settings,
    InBetween(Box<dialogs::InBetween>),
    /// Unsaved changes; `then` runs after Save or Don't Save.
    ConfirmDiscard(Pending),
}

#[derive(Clone, Copy)]
enum Pending {
    New,
    Open,
    Quit,
}

#[derive(Default)]
struct CommandPalette {
    open: bool,
    query: String,
    selected: usize,
}

pub struct App {
    doc: Document,
    path: Option<PathBuf>,
    st: EditorState,
    canvas: Canvas,
    timeline: Timeline,
    preview: Preview,
    workspace: Workspace,
    /// One layout per workspace, indexed like `Workspace::ALL`.
    docks: [DockState<Tab>; 2],
    appearance: Appearance,
    icons: Icons,
    dialog: Dialog,
    palette_ui: CommandPalette,
    renaming: Option<(gp_core::LayerId, String)>,
    allow_close: bool,
    last_title: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open_path: Option<PathBuf>) -> Self {
        let appearance: Appearance = load(cc, KEY_APPEARANCE).unwrap_or_default();
        appearance.apply(&cc.egui_ctx);
        let doc = Document::new(32, 32);
        let mut st = EditorState::new(doc.structure().layers[0].id);
        st.options = load::<ToolOptions>(cc, KEY_TOOL_OPTIONS).unwrap_or_default();
        st.onion = load::<Onion>(cc, KEY_ONION).unwrap_or_default();
        let docks = Workspace::ALL.map(|w| load(cc, w.storage_key()).unwrap_or_else(|| w.default_layout()));
        let mut app = Self {
            icons: Icons::new(&cc.egui_ctx, appearance.fg(), appearance.accent()),
            workspace: load(cc, KEY_WORKSPACE).unwrap_or(Workspace::Animate),
            docks,
            timeline: Timeline::default(),
            preview: Preview::default(),
            doc,
            path: None,
            st,
            canvas: Canvas::default(),
            appearance,
            dialog: Dialog::None,
            palette_ui: CommandPalette::default(),
            renaming: None,
            allow_close: false,
            last_title: String::new(),
        };
        if let Some(p) = open_path {
            let r = app.open_file(&p);
            app.report(&cc.egui_ctx, r);
        }
        app
    }

    // ---------- command routing ----------

    fn run(&mut self, ctx: &egui::Context, cmd: Cmd) {
        let outcome = match actions::apply(cmd, &mut self.doc, &mut self.st) {
            Some(o) => o,
            None => self.run_app_cmd(ctx, cmd),
        };
        self.report(ctx, outcome);
    }

    /// Commands that need dialogs, files or app-wide settings.
    fn run_app_cmd(&mut self, ctx: &egui::Context, cmd: Cmd) -> Outcome {
        match cmd {
            Cmd::NewSprite => self.guard_unsaved(ctx, Pending::New),
            Cmd::Open | Cmd::ImportPng => self.guard_unsaved(ctx, Pending::Open),
            Cmd::Save => self.save(false),
            Cmd::SaveAs => self.save(true),
            Cmd::ExportPng => {
                let img = gp_core::composite::composite_frame(&self.doc.sprite, self.doc.frame_id(self.st.active_frame)?);
                Ok(files::export_png(&img)?.map(|p| format!("Exported {}", p.display())))
            }
            Cmd::LoadPalette => {
                if let Some(p) = files::load_palette()? {
                    self.doc.set_palette(Owner::User, p)?;
                }
                Ok(None)
            }
            Cmd::SavePalette => Ok(files::save_palette(&self.doc.structure().palette)?.map(|p| format!("Saved {}", p.display()))),
            Cmd::ReplaceColor => self.show(Dialog::ReplaceColor { from: self.st.fg, to: self.st.bg }),
            Cmd::Settings => self.show(Dialog::Settings),
            Cmd::InBetween => self.show(Dialog::InBetween(Box::new(dialogs::InBetween::new(&self.doc, &self.st)))),
            Cmd::WorkspaceDraw => self.set_workspace(Workspace::Draw),
            Cmd::WorkspaceAnimate => self.set_workspace(Workspace::Animate),
            Cmd::CommandPalette => {
                self.palette_ui = CommandPalette { open: true, ..Default::default() };
                Ok(None)
            }
            Cmd::ToggleTheme => {
                self.appearance.theme = if self.appearance.is_dark() { ThemeKind::Light } else { ThemeKind::Dark };
                self.apply_appearance(ctx);
                Ok(None)
            }
            other => unreachable!("{other:?} is handled by actions::apply"),
        }
    }

    fn report(&mut self, ctx: &egui::Context, outcome: Outcome) {
        let msg = match outcome {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(e) => e.to_string(),
        };
        self.st.status = Some((msg, ctx.input(|i| i.time)));
    }

    fn show(&mut self, d: Dialog) -> Outcome {
        self.dialog = d;
        Ok(None)
    }

    // ---------- documents ----------

    fn set_document(&mut self, doc: Document, path: Option<PathBuf>) {
        self.st.reset_for(&doc);
        self.doc = doc;
        self.path = path;
    }

    fn open_file(&mut self, p: &std::path::Path) -> Outcome {
        let (sprite, path) = files::open(p)?;
        self.set_document(Document::from_sprite(sprite), path);
        Ok(None)
    }

    fn save(&mut self, save_as: bool) -> Outcome {
        let path = match (&self.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => match files::pick_save_project() {
                Some(p) => p,
                None => return Ok(None),
            },
        };
        gp_core::io::save_gpx(&self.doc.sprite, &path)?;
        self.doc.mark_saved();
        let msg = format!("Saved {}", path.display());
        self.path = Some(path);
        Ok(Some(msg))
    }

    fn guard_unsaved(&mut self, ctx: &egui::Context, next: Pending) -> Outcome {
        if self.doc.is_modified() {
            self.show(Dialog::ConfirmDiscard(next))
        } else {
            self.run_pending(ctx, next)
        }
    }

    fn run_pending(&mut self, ctx: &egui::Context, next: Pending) -> Outcome {
        match next {
            Pending::New => self.show(Dialog::NewSprite { w: self.doc.sprite.width(), h: self.doc.sprite.height() }),
            Pending::Open => match files::pick_open() {
                Some(p) => self.open_file(&p),
                None => Ok(None),
            },
            Pending::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                Ok(None)
            }
        }
    }

    fn set_workspace(&mut self, w: Workspace) -> Outcome {
        self.workspace = w;
        Ok(None)
    }

    fn dock_mut(&mut self) -> &mut DockState<Tab> {
        &mut self.docks[self.workspace as usize]
    }

    fn apply_appearance(&mut self, ctx: &egui::Context) {
        self.appearance.apply(ctx);
        self.icons = Icons::new(ctx, self.appearance.fg(), self.appearance.accent());
    }

    // ---------- input ----------

    fn collect_shortcuts(&self, ctx: &egui::Context, cmds: &mut Vec<Cmd>) {
        if self.palette_ui.open || !matches!(self.dialog, Dialog::None) || self.canvas.is_drawing() {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        ctx.input_mut(|i| {
            for &(c, s) in shortcut_table() {
                if !(typing && c.is_bare_key()) && i.consume_shortcut(&s) {
                    cmds.push(c);
                }
            }
            if !typing {
                // Aliases: `=` for zoom in without Shift, Backspace is "Delete" on Mac keyboards.
                for (key, c) in [(Key::Equals, Cmd::ZoomIn), (Key::Backspace, Cmd::ClearSelection), (Key::Escape, Cmd::Deselect)] {
                    if i.consume_key(Modifiers::NONE, key) {
                        cmds.push(c);
                    }
                }
            }
        });
    }

    // ---------- chrome ----------

    fn menu_bar(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.add(self.icons.image(Icon::Logo, 18.0));
            ui.label(RichText::new("GreatPixel").strong().color(self.appearance.accent()));
            ui.add_space(8.0);
            ui.menu_button("File", |ui| {
                menu_items(ui, &[Cmd::NewSprite, Cmd::Open, Cmd::Save, Cmd::SaveAs], cmds);
                ui.separator();
                menu_items(ui, &[Cmd::ImportPng, Cmd::ExportPng], cmds);
                ui.separator();
                menu_items(ui, &[Cmd::Settings], cmds);
            });
            ui.menu_button("Edit", |ui| {
                let h = &self.doc.history;
                let with = |base: &str, l: Option<&str>| l.map_or(base.to_owned(), |l| format!("{base} {l}"));
                menu_item(ui, Cmd::Undo, with("Undo", h.undo_label()), h.can_undo(), cmds);
                menu_item(ui, Cmd::Redo, with("Redo", h.redo_label()), h.can_redo(), cmds);
                ui.separator();
                menu_items(ui, &[Cmd::SelectAll, Cmd::Deselect, Cmd::ClearSelection], cmds);
                ui.separator();
                menu_items(ui, &[Cmd::CommandPalette], cmds);
            });
            ui.menu_button("Layer", |ui| menu_items(ui, &[Cmd::AddLayer, Cmd::DuplicateLayer, Cmd::DeleteLayer, Cmd::LayerUp, Cmd::LayerDown], cmds));
            ui.menu_button("Frame", |ui| {
                menu_items(ui, &[Cmd::NewFrame, Cmd::DuplicateFrame, Cmd::DeleteFrame, Cmd::MoveFrameLeft, Cmd::MoveFrameRight], cmds);
                ui.separator();
                menu_items(ui, &[Cmd::PlayPause, Cmd::ToggleLoop, Cmd::PrevFrame, Cmd::NextFrame, Cmd::FirstFrame, Cmd::LastFrame], cmds);
                ui.separator();
                menu_items(ui, &[Cmd::LinkCelToPrevious, Cmd::ClearCel, Cmd::NewTag, Cmd::InBetween, Cmd::ToggleOnion], cmds);
            });
            ui.menu_button("Effects", |ui| {
                ui.label(RichText::new("Active layer · selection only, if any").weak().small());
                menu_items(ui, &[Cmd::FlipH, Cmd::FlipV], cmds);
                ui.menu_button("Rotate", |ui| menu_items(ui, &[Cmd::Rotate90Cw, Cmd::Rotate90Ccw, Cmd::Rotate180], cmds));
                ui.menu_button("Shift", |ui| menu_items(ui, &[Cmd::ShiftLeft, Cmd::ShiftRight, Cmd::ShiftUp, Cmd::ShiftDown], cmds));
                ui.separator();
                menu_items(ui, &[Cmd::Outline, Cmd::ReplaceColor], cmds);
            });
            ui.menu_button("Tools", |ui| {
                menu_items(ui, &Tool::ALL.map(Cmd::Tool), cmds);
                ui.separator();
                menu_items(ui, &[Cmd::BrushBigger, Cmd::BrushSmaller, Cmd::TogglePixelPerfect, Cmd::ToggleMirrorX, Cmd::ToggleMirrorY, Cmd::SwapColors], cmds);
            });
            ui.menu_button("Palette", |ui| menu_items(ui, &panels::PALETTE_CMDS, cmds));
            ui.menu_button("View", |ui| {
                menu_items(ui, &[Cmd::ZoomIn, Cmd::ZoomOut, Cmd::ZoomFit, Cmd::Zoom100, Cmd::ToggleGrid, Cmd::ToggleTheme], cmds);
                ui.separator();
                menu_items(ui, &[Cmd::WorkspaceDraw, Cmd::WorkspaceAnimate], cmds);
                for tab in Tab::OPTIONAL {
                    let open = self.dock_mut().find_tab(&tab).is_some();
                    if ui.add_enabled(!open, egui::Button::new(format!("Show {}", tab.title()))).clicked() {
                        self.dock_mut().push_to_focused_leaf(tab);
                        ui.close();
                    }
                }
                if ui.button("Reset Workspace Layout").clicked() {
                    *self.dock_mut() = self.workspace.default_layout();
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = format!("Search commands…   {}", Cmd::CommandPalette.shortcut_text(ui.ctx()));
                let b = egui::Button::image_and_text(self.icons.image(Icon::Search, 14.0), RichText::new(label).weak());
                if ui.add(b.min_size(egui::vec2(220.0, 0.0))).clicked() {
                    cmds.push(Cmd::CommandPalette);
                }
                ui.separator();
                for (w, c) in Workspace::ALL.iter().rev().zip([Cmd::WorkspaceAnimate, Cmd::WorkspaceDraw]) {
                    if ui.selectable_label(self.workspace == *w, w.name()).on_hover_text(c.shortcut_text(ui.ctx())).clicked() {
                        cmds.push(c);
                    }
                }
            });
        });
    }

    fn command_palette(&mut self, ctx: &egui::Context, cmds: &mut Vec<Cmd>) {
        if !self.palette_ui.open {
            return;
        }
        let pal = &mut self.palette_ui;
        let mut matches: Vec<(i32, Cmd, String)> = Cmd::all()
            .into_iter()
            .filter(|&c| c != Cmd::CommandPalette)
            .filter_map(|c| {
                let label = c.label();
                fuzzy_score(&pal.query, &label).map(|s| (s, c, label))
            })
            .collect();
        matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        matches.truncate(12);

        let [up, down, enter, esc] =
            ctx.input_mut(|i| [Key::ArrowUp, Key::ArrowDown, Key::Enter, Key::Escape].map(|k| i.consume_key(Modifiers::NONE, k)));
        pal.selected = if down { pal.selected + 1 } else if up { pal.selected.saturating_sub(1) } else { pal.selected };
        pal.selected = pal.selected.min(matches.len().saturating_sub(1));
        let mut chosen = enter.then(|| matches.get(pal.selected).map(|m| m.1)).flatten();

        let modal = egui::Modal::new(egui::Id::unique("command_palette")).show(ctx, |ui| {
            ui.set_width(460.0);
            let r = ui.add(egui::TextEdit::singleline(&mut pal.query).hint_text("Type a command…").desired_width(f32::INFINITY));
            r.request_focus();
            if r.changed() {
                pal.selected = 0;
            }
            ui.add_space(4.0);
            for (i, (_, c, label)) in matches.iter().enumerate() {
                let b = egui::Button::selectable(i == pal.selected, label.as_str()).shortcut_text(c.shortcut_text(ctx));
                if ui.add_sized([ui.available_width(), 22.0], b).clicked() {
                    chosen = Some(*c);
                }
            }
            if matches.is_empty() {
                ui.label(RichText::new("No matching command").weak());
            }
        });
        if chosen.is_some() || esc || modal.should_close() {
            pal.open = false;
        }
        cmds.extend(chosen);
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let outcome = match &mut self.dialog {
            Dialog::None => return,
            Dialog::NewSprite { w, h } => match dialogs::new_sprite(ctx, w, h) {
                Choice::Ok => {
                    let doc = Document::new(*w, *h);
                    self.dialog = Dialog::None;
                    self.set_document(doc, None);
                    Ok(None)
                }
                Choice::Cancel => self.show(Dialog::None),
                Choice::Pending => Ok(None),
            },
            Dialog::ReplaceColor { from, to } => match dialogs::replace_color(ctx, from, to) {
                Choice::Ok => {
                    let (f, t) = (*from, *to);
                    self.dialog = Dialog::None;
                    actions::effect(&mut self.doc, &self.st, "Replace color", move |b| transform::replace_color(b, f, t)).map(|()| None)
                }
                Choice::Cancel => self.show(Dialog::None),
                Choice::Pending => Ok(None),
            },
            Dialog::InBetween(d) => match d.show(ctx, &self.doc, &self.st) {
                Choice::Ok => {
                    let params = d.params;
                    self.dialog = Dialog::None;
                    actions::insert_inbetweens(&mut self.doc, &mut self.st, &params)
                }
                Choice::Cancel => self.show(Dialog::None),
                Choice::Pending => Ok(None),
            },
            Dialog::Settings => {
                let (changed, open) = dialogs::settings(ctx, &mut self.appearance, &mut self.st.view.show_grid);
                if changed {
                    self.apply_appearance(ctx);
                }
                if !open {
                    self.dialog = Dialog::None;
                }
                Ok(None)
            }
            Dialog::ConfirmDiscard(next) => {
                let next = *next;
                match dialogs::confirm_discard(ctx) {
                    Some(Discard::Save) => {
                        self.dialog = Dialog::None;
                        match self.save(false) {
                            Ok(msg) if !self.doc.is_modified() => self.run_pending(ctx, next).map(|m| m.or(msg)),
                            other => other,
                        }
                    }
                    Some(Discard::DontSave) => {
                        self.dialog = Dialog::None;
                        self.run_pending(ctx, next)
                    }
                    Some(Discard::Cancel) => self.show(Dialog::None),
                    None => Ok(None),
                }
            }
        };
        self.report(ctx, outcome);
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self.path.as_ref().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("Untitled");
        let title = format!("{name}{} — GreatPixel", if self.doc.is_modified() { " •" } else { "" });
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && self.doc.is_modified() && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Dialog::ConfirmDiscard(Pending::Quit);
        }
        if self.st.status.as_ref().is_some_and(|(_, t)| ctx.input(|i| i.time) - t > STATUS_SECONDS) {
            self.st.status = None;
        }
        self.update_title(&ctx);
        let dt = ctx.input(|i| i.stable_dt).min(MAX_TICK_SECONDS);
        if self.st.tick(&self.doc, dt) {
            ctx.request_repaint();
        }

        let mut cmds = Vec::new();
        self.collect_shortcuts(&ctx, &mut cmds);

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui, &mut cmds));
        egui::Panel::bottom("status").exact_size(24.0).show(ui, |ui| panels::status_bar(ui, &self.doc, &self.st, self.path.as_deref()));
        egui::Panel::left("toolbar")
            .exact_size(48.0)
            .resizable(false)
            .show(ui, |ui| panels::toolbar(ui, &self.st, &self.icons, self.appearance.accent(), &mut cmds));

        let mut viewer = Viewer {
            doc: &mut self.doc,
            st: &mut self.st,
            canvas: &mut self.canvas,
            timeline: &mut self.timeline,
            preview: &mut self.preview,
            cmds: &mut cmds,
            icons: &self.icons,
            renaming: &mut self.renaming,
            canvas_bg: self.appearance.canvas_bg(),
            error: None,
        };
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            DockArea::new(&mut self.docks[self.workspace as usize])
                .style(egui_dock::Style::from_egui(ui.style()))
                .show_leaf_collapse_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_inside(ui, &mut viewer);
        });
        if let Some(e) = viewer.error.take() {
            self.report(&ctx, Ok(Some(e)));
        }

        self.command_palette(&ctx, &mut cmds);
        self.dialogs(&ctx);
        for c in cmds {
            self.run(&ctx, c);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, KEY_APPEARANCE, &self.appearance);
        eframe::set_value(storage, KEY_TOOL_OPTIONS, &self.st.options);
        eframe::set_value(storage, KEY_ONION, &self.st.onion);
        eframe::set_value(storage, KEY_WORKSPACE, &self.workspace);
        for (w, dock) in Workspace::ALL.iter().zip(&self.docks) {
            eframe::set_value(storage, w.storage_key(), dock);
        }
    }
}

fn load<T: serde::de::DeserializeOwned>(cc: &eframe::CreationContext<'_>, key: &str) -> Option<T> {
    cc.storage.and_then(|s| eframe::get_value(s, key))
}

/// All shortcuts, most specific first so ⌘⇧Z is not consumed by ⌘Z. Built once.
fn shortcut_table() -> &'static [(Cmd, egui::KeyboardShortcut)] {
    static TABLE: std::sync::OnceLock<Vec<(Cmd, egui::KeyboardShortcut)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut v: Vec<_> = Cmd::all().into_iter().filter_map(|c| c.shortcut().map(|s| (c, s))).collect();
        v.sort_by_key(|(_, s)| std::cmp::Reverse(s.modifiers.command as u8 + s.modifiers.shift as u8 + s.modifiers.alt as u8));
        v
    })
}

