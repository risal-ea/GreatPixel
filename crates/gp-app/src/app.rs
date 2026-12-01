//! App shell: owns the document and UI pieces, routes commands to the right layer, draws chrome.

use crate::{
    actions,
    canvas::Canvas,
    commands::{Cmd, fuzzy_score},
    dock::{self, Tab, Viewer},
    error::Outcome,
    files,
    icons::{Icon, Icons},
    panels,
    state::{EditorState, Tool, ToolOptions},
    theme::{Appearance, ThemeKind},
};
use egui::{Key, Modifiers, RichText};
use egui_dock::{DockArea, DockState};
use gp_core::{Document, Owner, Rgba, transform};
use std::path::PathBuf;

const KEY_APPEARANCE: &str = "appearance";
const KEY_TOOL_OPTIONS: &str = "tool_options";
const KEY_DOCK: &str = "dock_draw";
const STATUS_SECONDS: f64 = 4.0;

enum Dialog {
    None,
    NewSprite { w: u32, h: u32 },
    ReplaceColor { from: Rgba, to: Rgba },
    Settings,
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
    dock: DockState<Tab>,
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
        let load = |key| cc.storage.and_then(|s| eframe::get_value(s, key));
        let appearance: Appearance = load(KEY_APPEARANCE).unwrap_or_default();
        appearance.apply(&cc.egui_ctx);
        let doc = Document::new(32, 32);
        let mut st = EditorState::new(doc.structure().layers[0].id);
        st.options = cc.storage.and_then(|s| eframe::get_value::<ToolOptions>(s, KEY_TOOL_OPTIONS)).unwrap_or_default();
        let mut app = Self {
            icons: Icons::new(&cc.egui_ctx, appearance.fg(), appearance.accent()),
            dock: cc.storage.and_then(|s| eframe::get_value(s, KEY_DOCK)).unwrap_or_else(dock::draw_workspace),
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
        let ctx = ui.ctx().clone();
        let items = |ui: &mut egui::Ui, list: &[Cmd], cmds: &mut Vec<Cmd>| {
            for &c in list {
                menu_item(ui, &ctx, c, c.label(), true, cmds);
            }
        };
        egui::MenuBar::new().ui(ui, |ui| {
            ui.add(self.icons.image(Icon::Logo, 18.0));
            ui.label(RichText::new("GreatPixel").strong().color(self.appearance.accent()));
            ui.add_space(8.0);
            ui.menu_button("File", |ui| {
                items(ui, &[Cmd::NewSprite, Cmd::Open, Cmd::Save, Cmd::SaveAs], cmds);
                ui.separator();
                items(ui, &[Cmd::ImportPng, Cmd::ExportPng], cmds);
                ui.separator();
                items(ui, &[Cmd::Settings], cmds);
            });
            ui.menu_button("Edit", |ui| {
                let h = &self.doc.history;
                let with = |base: &str, l: Option<&str>| l.map_or(base.to_owned(), |l| format!("{base} {l}"));
                menu_item(ui, &ctx, Cmd::Undo, with("Undo", h.undo_label()), h.can_undo(), cmds);
                menu_item(ui, &ctx, Cmd::Redo, with("Redo", h.redo_label()), h.can_redo(), cmds);
                ui.separator();
                items(ui, &[Cmd::SelectAll, Cmd::Deselect, Cmd::ClearSelection], cmds);
                ui.separator();
                items(ui, &[Cmd::CommandPalette], cmds);
            });
            ui.menu_button("Layer", |ui| items(ui, &[Cmd::AddLayer, Cmd::DuplicateLayer, Cmd::DeleteLayer, Cmd::LayerUp, Cmd::LayerDown], cmds));
            ui.menu_button("Effects", |ui| {
                ui.label(RichText::new("Active layer · selection only, if any").weak().small());
                items(ui, &[Cmd::FlipH, Cmd::FlipV], cmds);
                ui.menu_button("Rotate", |ui| items(ui, &[Cmd::Rotate90Cw, Cmd::Rotate90Ccw, Cmd::Rotate180], cmds));
                ui.menu_button("Shift", |ui| items(ui, &[Cmd::ShiftLeft, Cmd::ShiftRight, Cmd::ShiftUp, Cmd::ShiftDown], cmds));
                ui.separator();
                items(ui, &[Cmd::Outline, Cmd::ReplaceColor], cmds);
            });
            ui.menu_button("Tools", |ui| {
                items(ui, &Tool::ALL.map(Cmd::Tool), cmds);
                ui.separator();
                items(ui, &[Cmd::BrushBigger, Cmd::BrushSmaller, Cmd::TogglePixelPerfect, Cmd::ToggleMirrorX, Cmd::ToggleMirrorY, Cmd::SwapColors], cmds);
            });
            ui.menu_button("Palette", |ui| items(ui, &panels::PALETTE_CMDS, cmds));
            ui.menu_button("View", |ui| {
                items(ui, &[Cmd::ZoomIn, Cmd::ZoomOut, Cmd::ZoomFit, Cmd::Zoom100, Cmd::ToggleGrid, Cmd::ToggleTheme], cmds);
                ui.separator();
                for tab in [Tab::Palette, Tab::Layers, Tab::History] {
                    if ui.add_enabled(self.dock.find_tab(&tab).is_none(), egui::Button::new(format!("Show {}", tab.title()))).clicked() {
                        self.dock.push_to_focused_leaf(tab);
                        ui.close();
                    }
                }
                if ui.button("Reset Layout").clicked() {
                    self.dock = dock::draw_workspace();
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = format!("Search commands…   {}", Cmd::CommandPalette.shortcut_text(&ctx));
                let b = egui::Button::image_and_text(self.icons.image(Icon::Search, 14.0), RichText::new(label).weak());
                if ui.add(b.min_size(egui::vec2(220.0, 0.0))).clicked() {
                    cmds.push(Cmd::CommandPalette);
                }
                ui.label(RichText::new("Draw").small().color(self.appearance.accent()))
                    .on_hover_text("Workspace — Animate, Tiles and Export arrive in later milestones");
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
            Dialog::NewSprite { w, h } => match new_sprite_dialog(ctx, w, h) {
                Choice::Ok => {
                    let (w, h) = (*w, *h);
                    self.dialog = Dialog::None;
                    self.set_document(Document::new(w, h), None);
                    Ok(None)
                }
                Choice::Cancel => self.show(Dialog::None),
                Choice::Pending => Ok(None),
            },
            Dialog::ReplaceColor { from, to } => match replace_color_dialog(ctx, from, to) {
                Choice::Ok => {
                    let (f, t) = (*from, *to);
                    self.dialog = Dialog::None;
                    actions::effect(&mut self.doc, &self.st, "Replace color", move |b| transform::replace_color(b, f, t)).map(|()| None)
                }
                Choice::Cancel => self.show(Dialog::None),
                Choice::Pending => Ok(None),
            },
            Dialog::Settings => {
                let (changed, open) = settings_window(ctx, &mut self.appearance, &mut self.st.view.show_grid);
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
                match confirm_discard_dialog(ctx) {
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
            cmds: &mut cmds,
            icons: &self.icons,
            renaming: &mut self.renaming,
            canvas_bg: self.appearance.canvas_bg(),
            error: None,
        };
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            DockArea::new(&mut self.dock)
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
        eframe::set_value(storage, KEY_DOCK, &self.dock);
    }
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

fn menu_item(ui: &mut egui::Ui, ctx: &egui::Context, c: Cmd, label: String, enabled: bool, cmds: &mut Vec<Cmd>) {
    let b = egui::Button::new(label).shortcut_text(c.shortcut_text(ctx));
    if ui.add_enabled(enabled, b).clicked() {
        cmds.push(c);
        ui.close();
    }
}

// ---------- dialog views (pure UI: they edit their fields and report a choice) ----------

enum Choice {
    Pending,
    Ok,
    Cancel,
}

fn modal_buttons(ui: &mut egui::Ui, ok: &str) -> Choice {
    ui.add_space(8.0);
    let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    ui.horizontal(|ui| {
        if ui.button(ok).clicked() || enter {
            Choice::Ok
        } else if ui.button("Cancel").clicked() || esc {
            Choice::Cancel
        } else {
            Choice::Pending
        }
    })
    .inner
}

fn new_sprite_dialog(ctx: &egui::Context, w: &mut u32, h: &mut u32) -> Choice {
    egui::Modal::new(egui::Id::unique("new_sprite"))
        .show(ctx, |ui| {
            ui.heading("New sprite");
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for s in [16, 24, 32, 48, 64, 128, 256] {
                    if ui.selectable_label(*w == s && *h == s, format!("{s}×{s}")).clicked() {
                        (*w, *h) = (s, s);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Width");
                ui.add(egui::DragValue::new(w).range(1..=2048));
                ui.label("Height");
                ui.add(egui::DragValue::new(h).range(1..=2048));
            });
            modal_buttons(ui, "Create")
        })
        .inner
}

fn replace_color_dialog(ctx: &egui::Context, from: &mut Rgba, to: &mut Rgba) -> Choice {
    egui::Modal::new(egui::Id::unique("replace_color"))
        .show(ctx, |ui| {
            ui.heading("Replace color");
            ui.label(RichText::new("Active layer, current frame (selection only, if any)").weak());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (label, c) in [("From", &mut *from), ("To", &mut *to)] {
                    ui.label(label);
                    let mut v = panels::c32(*c);
                    if ui.color_edit_button_srgba(&mut v).changed() {
                        *c = panels::rgba(v);
                    }
                }
            });
            modal_buttons(ui, "Replace")
        })
        .inner
}

/// Returns (appearance changed, still open).
fn settings_window(ctx: &egui::Context, a: &mut Appearance, show_grid: &mut bool) -> (bool, bool) {
    let mut changed = false;
    let mut open = true;
    egui::Window::new("Settings").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
        egui::Grid::new("settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            ui.label("Theme");
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut a.theme, ThemeKind::Dark, "Dark").changed();
                changed |= ui.radio_value(&mut a.theme, ThemeKind::Light, "Light").changed();
            });
            ui.end_row();
            ui.label("Accent color");
            let mut c = a.accent();
            if ui.color_edit_button_srgba(&mut c).changed() {
                a.accent = [c.r(), c.g(), c.b()];
                changed = true;
            }
            ui.end_row();
            ui.label("Interface scale");
            let r = ui.add(egui::Slider::new(&mut a.ui_scale, 0.8..=2.0).step_by(0.1));
            changed |= r.drag_stopped() || (r.changed() && !r.dragged());
            ui.end_row();
            ui.label("Pixel grid");
            ui.checkbox(show_grid, "Show at 800% and above");
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.label(RichText::new("AI providers and agent connections arrive in milestones 3–4.").weak().small());
    });
    (changed, open)
}

enum Discard {
    Save,
    DontSave,
    Cancel,
}

fn confirm_discard_dialog(ctx: &egui::Context) -> Option<Discard> {
    egui::Modal::new(egui::Id::unique("confirm_discard"))
        .show(ctx, |ui| {
            ui.heading("Unsaved changes");
            ui.label("Save changes to this sprite first?");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                [("Save", Discard::Save), ("Don't Save", Discard::DontSave), ("Cancel", Discard::Cancel)]
                    .into_iter()
                    .find_map(|(label, d)| ui.button(label).clicked().then_some(d))
            })
            .inner
        })
        .inner
}
