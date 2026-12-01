//! Tool definitions. Each tool's argument struct doubles as its JSON schema (doc comments become
//! field descriptions), so keep them precise: they are what agents read.

use crate::{
    Ctx, Effect, ToolError, ToolKind, ToolOutput, ToolResult, ToolSpec,
    encode::{self, Legend},
    tool,
};
use gp_core::{
    EditError, FrameId, LayerId, Palette, PixelBuffer, Rect, Rgba, Tag, TagDirection, TilesetId, composite, io::encode_png, raster, transform,
};
use gp_inbetween::TweenMode;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use ToolKind::{Edit, Read};

pub fn all() -> Vec<ToolSpec> {
    vec![
        tool("get_document_info", "Document info", Read, "Canvas size, palette, layers (top to bottom), frames, tags and the pixel legend. Call this first.", document_info),
        tool("read_pixels", "Read pixels", Read, "Pixels as text rows, one character per pixel (see legend; '.' = transparent). Omit `layer` for all visible layers combined.", read_pixels),
        tool("view_canvas", "View canvas", Read, "PNG image of a frame (all visible layers), scaled up for viewing.", view_canvas),
        tool("draw_grid", "Draw grid", Edit, "Draws text rows (same encoding as read_pixels, legend = document palette) at (x, y). Best way to draw sprites. Add missing colors with add_palette_colors first.", draw_grid),
        tool("draw_pixels", "Draw pixels", Edit, "Sets individual pixels.", draw_pixels),
        tool("draw_line", "Draw line", Edit, "Draws a 1px line between two points (inclusive).", draw_line),
        tool("draw_rect", "Draw rectangle", Edit, "Draws a rectangle between two corners (inclusive).", draw_rect),
        tool("draw_ellipse", "Draw ellipse", Edit, "Draws an ellipse inscribed in the rectangle between two corners.", draw_ellipse),
        tool("fill", "Fill", Edit, "Bucket fill from a point on one layer.", fill),
        tool("replace_color", "Replace color", Edit, "Replaces every pixel of one color with another on a layer's frame.", replace_color),
        tool("transform", "Transform", Edit, "Flips, rotates or shifts a layer's pixels in one frame.", transform_cel),
        tool("add_outline", "Add outline", Edit, "Adds a 1px outline around the layer's content.", add_outline),
        tool("clear_cel", "Clear cel", Edit, "Removes all pixels of a layer in one frame.", clear_cel),
        tool("add_layer", "Add layer", Edit, "Adds an empty layer.", add_layer),
        tool("set_layer", "Layer properties", Edit, "Renames a layer or changes its opacity/visibility. Locked layers cannot be changed.", set_layer),
        tool("add_frames", "Add frames", Edit, "Inserts frames after a frame, empty or as copies of it.", add_frames),
        tool("delete_frames", "Delete frames", Edit, "Deletes an inclusive frame range.", delete_frames),
        tool("set_frame_duration", "Frame duration", Edit, "Sets how long frames show, in milliseconds.", set_frame_duration),
        tool("create_tag", "Create tag", Edit, "Names a frame range as an animation (e.g. \"walk\"). Replaces a tag with the same name.", create_tag),
        tool("set_palette", "Set palette", Edit, "Replaces the whole palette.", set_palette),
        tool("add_palette_colors", "Add palette colors", Edit, "Appends colors to the palette (duplicates are skipped).", add_palette_colors),
        tool("generate_inbetweens", "Generate in-betweens", Edit, "Inserts frames between two keyframes, interpolated per layer, right after `from`.", generate_inbetweens),
        tool("create_tileset", "Create tileset", Edit, "Creates an empty tileset with a fixed tile size.", create_tileset),
        tool("add_tiles", "Add tiles", Edit, "Appends tiles to a tileset. Each tile is text rows (same encoding as draw_grid) exactly tile-sized. Returns the new tile indices.", add_tiles),
        tool("make_tileset_variants", "Make tile edge variants", Edit, "From one tile, adds the 9-tile terrain set (corners, edges, center) with a 1px border of `color`. Indices come back in order TL, T, TR, L, C, R, BL, B, BR.", make_tileset_variants),
        tool("add_tilemap_layer", "Add tilemap layer", Edit, "Adds a layer whose cels are grids of tiles from a tileset.", add_tilemap_layer),
        tool("place_tiles", "Place tiles", Edit, "Places tiles on a tilemap layer by grid cell (column, row). `tile: null` clears a cell.", place_tiles),
    ]
}

// ---------- argument helpers ----------

/// 1-based frame number → (0-based index, id).
fn frame(ctx: &Ctx, n: usize) -> Result<(usize, FrameId), ToolError> {
    let count = ctx.doc.structure().frames.len();
    let i = n.checked_sub(1).filter(|&i| i < count).ok_or_else(|| bad(format!("frame {n} does not exist (frames are 1–{count})")))?;
    Ok((i, ctx.doc.frame_id(i)?))
}

/// Layer by name (case-insensitive) or `#id`.
fn layer(ctx: &Ctx, name: &str) -> Result<LayerId, ToolError> {
    let s = ctx.doc.structure();
    let id = name.strip_prefix('#').and_then(|n| n.parse().ok()).map(LayerId);
    s.layers
        .iter()
        .find(|l| Some(l.id) == id || l.name.eq_ignore_ascii_case(name))
        .map(|l| l.id)
        .ok_or_else(|| bad(format!("no layer \"{name}\"; layers: {}", s.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(", "))))
}

/// `#rrggbb[aa]`, `transparent`, or a palette index like `3`.
fn color(ctx: &Ctx, s: &str) -> Result<Rgba, ToolError> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return Ok(Rgba::TRANSPARENT);
    }
    if let Ok(i) = s.parse::<usize>() {
        return ctx.doc.structure().palette.colors.get(i).copied().ok_or_else(|| bad(format!("palette has no index {i}")));
    }
    if s.starts_with('#') {
        return Rgba::from_hex(s).ok_or_else(|| bad(format!("bad color \"{s}\"")));
    }
    Err(bad(format!("color \"{s}\" must be #rrggbb, #rrggbbaa, transparent, or a palette index")))
}

fn bad(msg: impl Into<String>) -> ToolError {
    ToolError::BadArgs(msg.into())
}

/// Paints pixels and reports them (in drawing order) for live playback.
fn paint(ctx: &mut Ctx, layer_name: &str, frame_n: usize, px: Vec<(i32, i32, Rgba)>) -> ToolResult {
    let (l, (fi, f)) = (layer(ctx, layer_name)?, frame(ctx, frame_n)?);
    ctx.doc.paint_colors(ctx.owner, l, f, &px)?;
    let (w, h) = (ctx.doc.sprite.width() as i32, ctx.doc.sprite.height() as i32);
    let pixels: Vec<_> = px.iter().map(|&(x, y, _)| (x, y)).filter(|&(x, y)| x >= 0 && y >= 0 && x < w && y < h).collect();
    Ok(ToolOutput { text: format!("Drew {} pixels on \"{layer_name}\" frame {frame_n}.", pixels.len()), effect: Some(Effect { frame: fi, pixels }), image_png: None })
}

fn paint_points(ctx: &mut Ctx, layer_name: &str, frame_n: usize, pts: Vec<(i32, i32)>, c: &str) -> ToolResult {
    let c = color(ctx, c)?;
    paint(ctx, layer_name, frame_n, pts.into_iter().map(|(x, y)| (x, y, c)).collect())
}

/// Runs a whole-cel transform and reports the changed pixels.
fn buffer_op(ctx: &mut Ctx, layer_name: &str, frame_n: usize, label: &str, op: impl Fn(&PixelBuffer) -> PixelBuffer) -> ToolResult {
    let (l, (fi, f)) = (layer(ctx, layer_name)?, frame(ctx, frame_n)?);
    let before = ctx.doc.sprite.cel_buffer(l, f).cloned();
    ctx.doc.transform_cel(ctx.owner, label, l, f, None, op)?;
    let pixels = match (before, ctx.doc.sprite.cel_buffer(l, f)) {
        (Some(b), Some(a)) => changed_pixels(&b, a),
        _ => Vec::new(),
    };
    Ok(ToolOutput { text: format!("{label}: {} pixels changed on \"{layer_name}\" frame {frame_n}.", pixels.len()), effect: Some(Effect { frame: fi, pixels }), image_png: None })
}

fn changed_pixels(a: &PixelBuffer, b: &PixelBuffer) -> Vec<(i32, i32)> {
    let w = a.width() as usize;
    a.pixels().iter().zip(b.pixels()).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| ((i % w) as i32, (i / w) as i32)).collect()
}

fn ensure_unlocked(ctx: &Ctx, l: LayerId) -> Result<(), ToolError> {
    let layer = ctx.doc.layer(l)?;
    if layer.locked {
        return Err(EditError::LayerLocked(layer.name.clone()).into());
    }
    Ok(())
}

// ---------- read tools ----------

#[derive(Deserialize, JsonSchema)]
struct NoArgs {}

fn document_info(ctx: &mut Ctx, _: NoArgs) -> ToolResult {
    let s = ctx.doc.structure();
    let info = json!({
        "width": s.width,
        "height": s.height,
        "palette": s.palette.colors.iter().map(|c| c.to_hex()).collect::<Vec<_>>(),
        "layers_top_to_bottom": s.layers.iter().rev().map(|l| {
            let kind = s.layer_tileset(l.id).map_or_else(|| json!("pixel"), |t| json!({"tilemap": t.name}));
            json!({"name": l.name, "id": format!("#{}", l.id.0), "kind": kind, "visible": l.visible, "locked": l.locked, "opacity": l.opacity})
        }).collect::<Vec<_>>(),
        "tilesets": s.tilesets.iter().map(|t| json!({"name": t.name, "id": format!("#{}", t.id.0), "tile_w": t.tile_w, "tile_h": t.tile_h, "tiles": t.tiles.len()})).collect::<Vec<_>>(),
        "frames": s.frames.iter().enumerate().map(|(i, f)| json!({"frame": i + 1, "duration_ms": f.duration_ms})).collect::<Vec<_>>(),
        "tags": s.tags.iter().map(|t| json!({"name": t.name, "from": t.from + 1, "to": t.to + 1, "direction": format!("{:?}", t.direction)})).collect::<Vec<_>>(),
        "pixel_legend": Legend::from_palette(&s.palette).describe(),
        "notes": "Frames are 1-based. Locked layers are read-only. Coordinates start at the top-left (0, 0).",
    });
    Ok(ToolOutput::text(serde_json::to_string_pretty(&info).expect("json")))
}

#[derive(Deserialize, JsonSchema)]
struct ReadPixels {
    /// 1-based frame number.
    frame: usize,
    /// Layer name; omit for all visible layers combined.
    layer: Option<String>,
    /// Region to read (defaults to the whole canvas).
    x: Option<u32>,
    y: Option<u32>,
    w: Option<u32>,
    h: Option<u32>,
}

fn read_pixels(ctx: &mut Ctx, a: ReadPixels) -> ToolResult {
    let (_, f) = frame(ctx, a.frame)?;
    let buf = match &a.layer {
        Some(name) => {
            let l = ctx.doc.layer(layer(ctx, name)?)?;
            ctx.doc.sprite.layer_image(l, f).map(|c| c.into_owned()).unwrap_or_else(|| PixelBuffer::new(ctx.doc.sprite.width(), ctx.doc.sprite.height()))
        }
        None => composite::composite_frame(&ctx.doc.sprite, f),
    };
    let (x, y) = (a.x.unwrap_or(0), a.y.unwrap_or(0));
    let rect = Rect::from_corners(
        x as i32,
        y as i32,
        (x + a.w.unwrap_or(buf.width()).max(1) - 1) as i32,
        (y + a.h.unwrap_or(buf.height()).max(1) - 1) as i32,
        buf.width(),
        buf.height(),
    )
    .ok_or_else(|| bad("region is outside the canvas"))?;
    let legend = Legend::for_region(&ctx.doc.structure().palette, &buf, rect);
    let rows = encode::encode(&buf, rect, &legend);
    Ok(ToolOutput::text(format!("Region x={} y={} w={} h={}\nLegend: {}\n{}", rect.x, rect.y, rect.w, rect.h, legend.describe(), rows.join("\n"))))
}

#[derive(Deserialize, JsonSchema)]
struct ViewCanvas {
    /// 1-based frame number.
    frame: usize,
    /// Integer upscale factor (default: fit within 512 px).
    scale: Option<u32>,
}

fn view_canvas(ctx: &mut Ctx, a: ViewCanvas) -> ToolResult {
    let (_, f) = frame(ctx, a.frame)?;
    let img = composite::composite_frame(&ctx.doc.sprite, f);
    let fit = (512 / img.width().max(img.height()).max(1)).max(1);
    let scale = a.scale.unwrap_or(fit).clamp(1, 32);
    let big = transform::scale_nearest(&img, scale);
    let png = encode_png(&big).map_err(|e| bad(e.to_string()))?;
    Ok(ToolOutput { text: format!("Frame {} at {scale}x ({}×{} px).", a.frame, img.width(), img.height()), image_png: Some(png), effect: None })
}

// ---------- drawing tools ----------

#[derive(Deserialize, JsonSchema)]
struct DrawGrid {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    /// Top-left position of the first row.
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    /// One string per row; each character is a legend color, '.' = transparent.
    rows: Vec<String>,
    /// If true, '.' erases pixels; otherwise '.' leaves them unchanged.
    #[serde(default)]
    erase: bool,
}

fn draw_grid(ctx: &mut Ctx, a: DrawGrid) -> ToolResult {
    let legend = Legend::from_palette(&ctx.doc.structure().palette);
    let px = encode::decode(&a.rows, a.x, a.y, &legend, a.erase).map_err(bad)?;
    paint(ctx, &a.layer, a.frame, px)
}

#[derive(Deserialize, JsonSchema)]
struct Pixel {
    x: i32,
    y: i32,
    /// `#rrggbb`, `#rrggbbaa`, `transparent`, or a palette index.
    color: String,
}

#[derive(Deserialize, JsonSchema)]
struct DrawPixels {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    pixels: Vec<Pixel>,
}

fn draw_pixels(ctx: &mut Ctx, a: DrawPixels) -> ToolResult {
    let px = a.pixels.iter().map(|p| Ok((p.x, p.y, color(ctx, &p.color)?))).collect::<Result<Vec<_>, ToolError>>()?;
    paint(ctx, &a.layer, a.frame, px)
}

#[derive(Deserialize, JsonSchema)]
struct Shape {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    /// `#rrggbb`, `#rrggbbaa`, `transparent`, or a palette index.
    color: String,
    /// Fill the shape (rectangles and ellipses only).
    #[serde(default)]
    filled: bool,
}

fn draw_line(ctx: &mut Ctx, a: Shape) -> ToolResult {
    paint_points(ctx, &a.layer, a.frame, raster::line(a.x0, a.y0, a.x1, a.y1), &a.color)
}

fn draw_rect(ctx: &mut Ctx, a: Shape) -> ToolResult {
    paint_points(ctx, &a.layer, a.frame, raster::rect(a.x0, a.y0, a.x1, a.y1, a.filled), &a.color)
}

fn draw_ellipse(ctx: &mut Ctx, a: Shape) -> ToolResult {
    paint_points(ctx, &a.layer, a.frame, raster::ellipse(a.x0, a.y0, a.x1, a.y1, a.filled), &a.color)
}

#[derive(Deserialize, JsonSchema)]
struct Fill {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    x: i32,
    y: i32,
    color: String,
    /// Only the connected region (default true); false replaces every matching pixel.
    #[serde(default = "yes")]
    contiguous: bool,
}

fn yes() -> bool {
    true
}

fn fill(ctx: &mut Ctx, a: Fill) -> ToolResult {
    let (l, (_, f)) = (layer(ctx, &a.layer)?, frame(ctx, a.frame)?);
    let empty = PixelBuffer::new(ctx.doc.sprite.width(), ctx.doc.sprite.height());
    let pts = raster::flood_fill(ctx.doc.sprite.cel_buffer(l, f).unwrap_or(&empty), a.x, a.y, a.contiguous);
    paint_points(ctx, &a.layer, a.frame, pts, &a.color)
}

#[derive(Deserialize, JsonSchema)]
struct ReplaceColor {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    from: String,
    to: String,
}

fn replace_color(ctx: &mut Ctx, a: ReplaceColor) -> ToolResult {
    let (from, to) = (color(ctx, &a.from)?, color(ctx, &a.to)?);
    buffer_op(ctx, &a.layer, a.frame, "Replace color", move |b| transform::replace_color(b, from, to))
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum TransformOp {
    FlipH,
    FlipV,
    RotateCw,
    RotateCcw,
    Rotate180,
    /// Move by (dx, dy); pixels leaving the canvas wrap around if `wrap` is true.
    Shift,
}

#[derive(Deserialize, JsonSchema)]
struct Transform {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    op: TransformOp,
    #[serde(default)]
    dx: i32,
    #[serde(default)]
    dy: i32,
    #[serde(default)]
    wrap: bool,
}

fn transform_cel(ctx: &mut Ctx, a: Transform) -> ToolResult {
    let (dx, dy, wrap) = (a.dx, a.dy, a.wrap);
    buffer_op(ctx, &a.layer, a.frame, "Transform", move |b| match a.op {
        TransformOp::FlipH => transform::flip_h(b),
        TransformOp::FlipV => transform::flip_v(b),
        TransformOp::RotateCw => transform::rotate_90_cw(b),
        TransformOp::RotateCcw => transform::rotate_90_ccw(b),
        TransformOp::Rotate180 => transform::rotate_180(b),
        TransformOp::Shift => transform::shift(b, dx, dy, wrap),
    })
}

#[derive(Deserialize, JsonSchema)]
struct Outline {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    color: String,
    /// Also outline diagonally adjacent pixels.
    #[serde(default)]
    diagonal: bool,
}

fn add_outline(ctx: &mut Ctx, a: Outline) -> ToolResult {
    let c = color(ctx, &a.color)?;
    buffer_op(ctx, &a.layer, a.frame, "Outline", move |b| transform::outline(b, c, a.diagonal))
}

#[derive(Deserialize, JsonSchema)]
struct CelRef {
    layer: String,
    /// 1-based frame number.
    frame: usize,
}

fn clear_cel(ctx: &mut Ctx, a: CelRef) -> ToolResult {
    let (l, (_, f)) = (layer(ctx, &a.layer)?, frame(ctx, a.frame)?);
    ctx.doc.clear_cel(ctx.owner, l, f)?;
    Ok(ToolOutput::text(format!("Cleared \"{}\" frame {}.", a.layer, a.frame)))
}

// ---------- structure tools ----------

#[derive(Deserialize, JsonSchema)]
struct AddLayer {
    name: String,
    /// Put the new layer directly above this layer (default: on top).
    above: Option<String>,
}

fn add_layer(ctx: &mut Ctx, a: AddLayer) -> ToolResult {
    let above = a.above.as_deref().map(|n| layer(ctx, n)).transpose()?;
    ctx.doc.add_layer(ctx.owner, &a.name, above)?;
    Ok(ToolOutput::text(format!("Added layer \"{}\".", a.name)))
}

#[derive(Deserialize, JsonSchema)]
struct SetLayer {
    layer: String,
    rename: Option<String>,
    /// 0.0–1.0
    opacity: Option<f32>,
    visible: Option<bool>,
}

fn set_layer(ctx: &mut Ctx, a: SetLayer) -> ToolResult {
    let l = layer(ctx, &a.layer)?;
    ensure_unlocked(ctx, l)?;
    if let Some(v) = a.visible {
        ctx.doc.set_layer_visible(l, v);
    }
    ctx.doc.update_layer(ctx.owner, l, |x| {
        if let Some(n) = a.rename.filter(|n| !n.trim().is_empty()) {
            x.name = n;
        }
        if let Some(o) = a.opacity {
            x.opacity = o.clamp(0.0, 1.0);
        }
    })?;
    Ok(ToolOutput::text(format!("Updated layer \"{}\".", a.layer)))
}

#[derive(Deserialize, JsonSchema)]
struct AddFrames {
    /// Insert after this 1-based frame.
    after: usize,
    #[serde(default = "one")]
    count: usize,
    /// Copy the `after` frame's pixels into the new frames instead of leaving them empty.
    #[serde(default)]
    duplicate: bool,
}

fn one() -> usize {
    1
}

fn add_frames(ctx: &mut Ctx, a: AddFrames) -> ToolResult {
    let (i, _) = frame(ctx, a.after)?;
    if a.count == 0 || a.count > 64 {
        return Err(bad("count must be 1–64"));
    }
    for k in 0..a.count {
        ctx.doc.add_frame(ctx.owner, i + k, a.duplicate)?;
    }
    Ok(ToolOutput::text(format!("Added {} frame(s) after frame {}; now {} frames.", a.count, a.after, ctx.doc.structure().frames.len())))
}

#[derive(Deserialize, JsonSchema)]
struct FrameRange {
    /// First 1-based frame.
    from: usize,
    /// Last 1-based frame (inclusive).
    to: usize,
}

fn delete_frames(ctx: &mut Ctx, a: FrameRange) -> ToolResult {
    let ((from, _), (to, _)) = (frame(ctx, a.from)?, frame(ctx, a.to)?);
    if from > to || to - from + 1 >= ctx.doc.structure().frames.len() {
        return Err(bad("range must be ordered and leave at least one frame"));
    }
    // Deleting frames would destroy locked layers' pixels too.
    let s = ctx.doc.structure();
    for l in s.layers.iter().filter(|l| l.locked) {
        if (from..=to).any(|i| ctx.doc.sprite.cel_buffer(l.id, s.frames[i].id).is_some_and(|b| !b.is_empty())) {
            return Err(EditError::LayerLocked(l.name.clone()).into());
        }
    }
    for i in (from..=to).rev() {
        ctx.doc.remove_frame(ctx.owner, i)?;
    }
    Ok(ToolOutput::text(format!("Deleted frames {}–{}.", a.from, a.to)))
}

#[derive(Deserialize, JsonSchema)]
struct FrameDuration {
    from: usize,
    to: usize,
    /// Milliseconds each frame is shown (1–60000).
    ms: u32,
}

fn set_frame_duration(ctx: &mut Ctx, a: FrameDuration) -> ToolResult {
    let ((from, _), (to, _)) = (frame(ctx, a.from)?, frame(ctx, a.to)?);
    for i in from..=to {
        ctx.doc.set_frame_duration(ctx.owner, i, a.ms)?;
    }
    Ok(ToolOutput::text(format!("Frames {}–{} now last {} ms.", a.from, a.to, a.ms)))
}

#[derive(Deserialize, JsonSchema, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
enum Direction {
    #[default]
    Forward,
    Reverse,
    PingPong,
}

#[derive(Deserialize, JsonSchema)]
struct CreateTag {
    name: String,
    from: usize,
    to: usize,
    #[serde(default)]
    direction: Direction,
}

fn create_tag(ctx: &mut Ctx, a: CreateTag) -> ToolResult {
    let ((from, _), (to, _)) = (frame(ctx, a.from)?, frame(ctx, a.to)?);
    let direction = match a.direction {
        Direction::Forward => TagDirection::Forward,
        Direction::Reverse => TagDirection::Reverse,
        Direction::PingPong => TagDirection::PingPong,
    };
    ctx.doc.add_tag(ctx.owner, Tag { name: a.name.clone(), from, to, direction, color: Rgba::rgb(230, 159, 0) })?;
    Ok(ToolOutput::text(format!("Tagged frames {}–{} as \"{}\".", a.from, a.to, a.name)))
}

#[derive(Deserialize, JsonSchema)]
struct Colors {
    /// `#rrggbb` or `#rrggbbaa` colors.
    colors: Vec<String>,
}

fn parse_colors(ctx: &Ctx, a: &Colors) -> Result<Vec<Rgba>, ToolError> {
    a.colors.iter().map(|c| color(ctx, c)).collect()
}

fn set_palette(ctx: &mut Ctx, a: Colors) -> ToolResult {
    let colors = parse_colors(ctx, &a)?;
    if colors.is_empty() {
        return Err(bad("palette needs at least one color"));
    }
    let n = colors.len();
    ctx.doc.set_palette(ctx.owner, Palette { colors })?;
    Ok(ToolOutput::text(format!("Palette set ({n} colors). Legend: {}", Legend::from_palette(&ctx.doc.structure().palette).describe())))
}

fn add_palette_colors(ctx: &mut Ctx, a: Colors) -> ToolResult {
    let mut p = ctx.doc.structure().palette.clone();
    for c in parse_colors(ctx, &a)? {
        if !c.is_transparent() && !p.colors.contains(&c) {
            p.colors.push(c);
        }
    }
    ctx.doc.set_palette(ctx.owner, p)?;
    Ok(ToolOutput::text(format!("Legend: {}", Legend::from_palette(&ctx.doc.structure().palette).describe())))
}

#[derive(Deserialize, JsonSchema, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
enum Mode {
    /// Slide each layer between its positions.
    #[default]
    Translate,
    /// Track same-colored blobs separately.
    Clusters,
    /// No motion; stepped timing.
    Hold,
}

#[derive(Deserialize, JsonSchema)]
struct Inbetweens {
    /// 1-based first keyframe.
    from: usize,
    /// 1-based second keyframe (after `from`).
    to: usize,
    /// Frames to insert (1–32).
    count: usize,
    #[serde(default)]
    mode: Mode,
    /// Only tween these layers (others hold). Default: all unlocked layers.
    layers: Option<Vec<String>>,
}

fn generate_inbetweens(ctx: &mut Ctx, a: Inbetweens) -> ToolResult {
    let ((from, ff), (to, ft)) = (frame(ctx, a.from)?, frame(ctx, a.to)?);
    if from >= to || a.count == 0 || a.count > 32 {
        return Err(bad("need from < to and count 1–32"));
    }
    let wanted = a.layers.as_ref().map(|names| names.iter().map(|n| layer(ctx, n)).collect::<Result<Vec<_>, _>>()).transpose()?;
    let tweened: Vec<LayerId> =
        ctx.doc.structure().layers.iter().filter(|l| !l.locked && wanted.as_ref().is_none_or(|w| w.contains(&l.id))).map(|l| l.id).collect();
    let mode = match a.mode {
        Mode::Translate => TweenMode::Translate,
        Mode::Clusters => TweenMode::Clusters,
        Mode::Hold => TweenMode::Hold,
    };
    let frames = gp_inbetween::plan_frames(&ctx.doc.sprite, ff, ft, a.count, mode, &tweened);
    let duration = ctx.doc.structure().frames[from].duration_ms;
    ctx.doc.insert_frames(ctx.owner, "In-between", from + 1, duration, frames)?;
    Ok(ToolOutput::text(format!("Inserted {} frame(s) after frame {}; the old frame {} is now frame {}.", a.count, a.from, a.to, a.to + a.count)))
}

// ---------- tiles ----------

/// Tileset by name (case-insensitive) or `#id`.
fn tileset(ctx: &Ctx, name: &str) -> Result<TilesetId, ToolError> {
    let s = ctx.doc.structure();
    let id = name.strip_prefix('#').and_then(|n| n.parse().ok()).map(TilesetId);
    s.tilesets
        .iter()
        .find(|t| Some(t.id) == id || t.name.eq_ignore_ascii_case(name))
        .map(|t| t.id)
        .ok_or_else(|| bad(format!("no tileset \"{name}\"; tilesets: {}", s.tilesets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", "))))
}

#[derive(Deserialize, JsonSchema)]
struct CreateTileset {
    name: String,
    tile_w: u32,
    tile_h: u32,
}

fn create_tileset(ctx: &mut Ctx, a: CreateTileset) -> ToolResult {
    ctx.doc.add_tileset(ctx.owner, &a.name, a.tile_w, a.tile_h)?;
    Ok(ToolOutput::text(format!("Created tileset \"{}\" ({}×{} tiles).", a.name, a.tile_w, a.tile_h)))
}

#[derive(Deserialize, JsonSchema)]
struct AddTiles {
    tileset: String,
    /// Each tile: `tile_h` rows of `tile_w` characters (legend = document palette, '.' = transparent).
    tiles: Vec<Vec<String>>,
}

fn add_tiles(ctx: &mut Ctx, a: AddTiles) -> ToolResult {
    let id = tileset(ctx, &a.tileset)?;
    let ts = ctx.doc.structure().tileset(id).expect("found above");
    let (tw, th) = (ts.tile_w, ts.tile_h);
    let legend = Legend::from_palette(&ctx.doc.structure().palette);
    let tiles = a
        .tiles
        .iter()
        .enumerate()
        .map(|(i, rows)| {
            if rows.len() != th as usize || rows.iter().any(|r| r.chars().count() != tw as usize) {
                return Err(bad(format!("tile {i} must be {th} rows of {tw} characters")));
            }
            let mut buf = PixelBuffer::new(tw, th);
            for (x, y, c) in encode::decode(rows, 0, 0, &legend, true).map_err(bad)? {
                buf.set(x, y, c);
            }
            Ok(buf)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let indices = ctx.doc.add_tiles(ctx.owner, id, tiles)?;
    Ok(ToolOutput::text(format!("Added tiles {indices:?} to \"{}\".", a.tileset)))
}

#[derive(Deserialize, JsonSchema)]
struct TileVariants {
    tileset: String,
    /// Index of the base tile.
    tile: u32,
    /// Border color.
    color: String,
}

fn make_tileset_variants(ctx: &mut Ctx, a: TileVariants) -> ToolResult {
    let (id, c) = (tileset(ctx, &a.tileset)?, color(ctx, &a.color)?);
    let indices = ctx.doc.add_edge_variants(ctx.owner, id, a.tile, c)?;
    Ok(ToolOutput::text(format!("Added edge variants (TL, T, TR, L, C, R, BL, B, BR) as tiles {indices:?}.")))
}

#[derive(Deserialize, JsonSchema)]
struct AddTilemapLayer {
    name: String,
    tileset: String,
}

fn add_tilemap_layer(ctx: &mut Ctx, a: AddTilemapLayer) -> ToolResult {
    let id = tileset(ctx, &a.tileset)?;
    ctx.doc.add_tilemap_layer(ctx.owner, &a.name, id, None)?;
    Ok(ToolOutput::text(format!("Added tilemap layer \"{}\" using \"{}\".", a.name, a.tileset)))
}

#[derive(Deserialize, JsonSchema)]
struct TileCell {
    col: u32,
    row: u32,
    /// Tile index, or null to clear the cell.
    tile: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct PlaceTiles {
    layer: String,
    /// 1-based frame number.
    frame: usize,
    cells: Vec<TileCell>,
}

fn place_tiles(ctx: &mut Ctx, a: PlaceTiles) -> ToolResult {
    let (l, (fi, f)) = (layer(ctx, &a.layer)?, frame(ctx, a.frame)?);
    let cells: Vec<_> = a.cells.iter().map(|c| (c.col, c.row, c.tile)).collect();
    let changed = ctx.doc.set_tiles(ctx.owner, l, f, &cells)?;
    // Replay tile by tile: every pixel of each placed cell, in placement order.
    let ts = ctx.doc.structure().layer_tileset(l).expect("set_tiles checked the layer");
    let (tw, th, w, h) = (ts.tile_w as i32, ts.tile_h as i32, ctx.doc.sprite.width() as i32, ctx.doc.sprite.height() as i32);
    let pixels = cells
        .iter()
        .flat_map(|&(c, r, _)| (0..th).flat_map(move |y| (0..tw).map(move |x| (c as i32 * tw + x, r as i32 * th + y))))
        .filter(|&(x, y)| x < w && y < h)
        .collect();
    Ok(ToolOutput { text: format!("Changed {changed} cell(s) on \"{}\" frame {}.", a.layer, a.frame), effect: Some(Effect { frame: fi, pixels }), image_png: None })
}

#[cfg(test)]
mod tests {
    use crate::{ToolKind, call, specs};
    use gp_core::{Document, Owner, Rgba};
    use serde_json::json;

    const AGENT: Owner = Owner::Agent(1);

    fn doc() -> Document {
        Document::new(8, 8)
    }

    #[test]
    fn every_spec_has_an_object_schema_and_unique_name() {
        let mut names = std::collections::HashSet::new();
        for s in specs() {
            assert!(names.insert(s.name), "duplicate {}", s.name);
            assert_eq!(s.schema["type"], "object", "{}", s.name);
            assert!(!s.description.is_empty());
        }
    }

    #[test]
    fn draw_grid_then_read_back() {
        let mut d = doc();
        let out = call(&mut d, AGENT, "draw_grid", json!({"layer": "Layer 1", "frame": 1, "x": 1, "y": 1, "rows": ["01", "10"]})).unwrap();
        assert_eq!(out.effect.unwrap().pixels.len(), 4);
        let read = call(&mut d, AGENT, "read_pixels", json!({"frame": 1, "x": 1, "y": 1, "w": 2, "h": 2})).unwrap();
        assert!(read.text.ends_with("01\n10"), "{}", read.text);
        assert_eq!(d.history.entries().len(), 1, "one undo step per call");
        assert_eq!(d.history.entries()[0].owner, AGENT);
    }

    #[test]
    fn errors_are_helpful() {
        let mut d = doc();
        let e = call(&mut d, AGENT, "draw_line", json!({"layer": "Nope", "frame": 1, "x0": 0, "y0": 0, "x1": 1, "y1": 1, "color": "#ff0000"})).unwrap_err();
        assert!(e.to_string().contains("Layer 1"), "{e}");
        let e = call(&mut d, AGENT, "draw_line", json!({"layer": "Layer 1", "frame": 9, "x0": 0, "y0": 0, "x1": 1, "y1": 1, "color": "#ff0000"})).unwrap_err();
        assert!(e.to_string().contains("1–1"), "{e}");
        assert!(call(&mut d, AGENT, "nope", json!({})).is_err());
    }

    #[test]
    fn locked_layers_are_read_only() {
        let mut d = doc();
        let l = d.structure().layers[0].id;
        d.update_layer(Owner::User, l, |x| x.locked = true).unwrap();
        assert!(call(&mut d, AGENT, "draw_pixels", json!({"layer": "Layer 1", "frame": 1, "pixels": [{"x": 0, "y": 0, "color": "#000000"}]})).is_err());
        assert!(call(&mut d, AGENT, "set_layer", json!({"layer": "Layer 1", "rename": "x"})).is_err());
    }

    #[test]
    fn frames_tags_and_inbetweens() {
        let mut d = doc();
        call(&mut d, AGENT, "draw_pixels", json!({"layer": "Layer 1", "frame": 1, "pixels": [{"x": 0, "y": 0, "color": "0"}]})).unwrap();
        call(&mut d, AGENT, "add_frames", json!({"after": 1})).unwrap();
        call(&mut d, AGENT, "draw_pixels", json!({"layer": "Layer 1", "frame": 2, "pixels": [{"x": 4, "y": 0, "color": "0"}]})).unwrap();
        call(&mut d, AGENT, "generate_inbetweens", json!({"from": 1, "to": 2, "count": 1})).unwrap();
        call(&mut d, AGENT, "create_tag", json!({"name": "slide", "from": 1, "to": 3, "direction": "ping_pong"})).unwrap();
        assert_eq!(d.structure().frames.len(), 3);
        let mid = d.sprite.cel_buffer(d.structure().layers[0].id, d.frame_id(1).unwrap()).unwrap();
        assert_eq!(mid.get(2, 0), Some(Rgba::BLACK));
        assert_eq!(d.structure().tags[0].to, 2);
    }

    #[test]
    fn tiles_end_to_end() {
        let mut d = doc();
        call(&mut d, AGENT, "create_tileset", json!({"name": "ground", "tile_w": 2, "tile_h": 2})).unwrap();
        call(&mut d, AGENT, "add_tiles", json!({"tileset": "ground", "tiles": [["00", "00"]]})).unwrap();
        assert!(call(&mut d, AGENT, "add_tiles", json!({"tileset": "ground", "tiles": [["0"]]})).is_err(), "wrong size");
        call(&mut d, AGENT, "make_tileset_variants", json!({"tileset": "ground", "tile": 0, "color": "#ffffff"})).unwrap();
        call(&mut d, AGENT, "add_tilemap_layer", json!({"name": "Map", "tileset": "ground"})).unwrap();
        let out = call(&mut d, AGENT, "place_tiles", json!({"layer": "Map", "frame": 1, "cells": [{"col": 1, "row": 0, "tile": 0}]})).unwrap();
        assert_eq!(out.effect.unwrap().pixels.len(), 4);
        let read = call(&mut d, AGENT, "read_pixels", json!({"frame": 1, "layer": "Map", "x": 2, "y": 0, "w": 2, "h": 1})).unwrap();
        assert!(read.text.ends_with("00"), "{}", read.text);
        let info = call(&mut d, AGENT, "get_document_info", json!({})).unwrap();
        assert!(info.text.contains("\"tiles\": 10"), "{}", info.text);
        assert!(call(&mut d, AGENT, "draw_pixels", json!({"layer": "Map", "frame": 1, "pixels": [{"x": 0, "y": 0, "color": "0"}]})).is_err());
    }

    #[test]
    fn view_canvas_returns_png_and_reads_do_not_record_history() {
        let mut d = doc();
        let out = call(&mut d, AGENT, "view_canvas", json!({"frame": 1})).unwrap();
        assert!(out.image_png.unwrap().starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(d.history.entries().is_empty());
        assert!(specs().iter().any(|s| s.kind == ToolKind::Read));
    }
}
