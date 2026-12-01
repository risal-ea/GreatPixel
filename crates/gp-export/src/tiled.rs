//! Tiled map editor export: each tileset as PNG + `.tsj`/`.tsx`, the map as `.tmj` (JSON) and
//! `.tmx` (XML). Tilemap layers become tile layers; pixel layers become image layers.

use crate::{ExportError, OutputFile, png_file, sanitize};
use gp_core::{FrameId, LayerKind, PixelBuffer, Rect, Sprite, Tileset};
use serde_json::json;
use std::fmt::Write;

const VERSION: &str = "1.10";

/// A tileset's tiles laid out in a near-square grid; returns (image, columns).
pub fn tileset_image(sprite: &Sprite, ts: &Tileset) -> (PixelBuffer, u32) {
    let n = ts.tiles.len().max(1) as u32;
    let cols = (n as f64).sqrt().ceil() as u32;
    let rows = n.div_ceil(cols);
    let mut img = PixelBuffer::new(cols * ts.tile_w, rows * ts.tile_h);
    for i in 0..ts.tiles.len() as u32 {
        if let Some(t) = sprite.tile(ts, i) {
            img.write_rect(Rect::new((i % cols) * ts.tile_w, (i / cols) * ts.tile_h, ts.tile_w, ts.tile_h), t.pixels());
        }
    }
    (img, cols)
}

pub fn files(sprite: &Sprite, frame: FrameId, base: &str) -> Result<Vec<OutputFile>, ExportError> {
    let s = &sprite.structure;
    let used: Vec<&Tileset> = s.tilesets.iter().filter(|t| s.layers.iter().any(|l| l.kind == LayerKind::Tilemap { tileset: t.id })).collect();
    let first = used.first().ok_or_else(|| ExportError::Invalid("no tilemap layers to export; add one in the Tiles panel".into()))?;
    let (tw, th) = (first.tile_w, first.tile_h);
    if let Some(t) = used.iter().find(|t| (t.tile_w, t.tile_h) != (tw, th)) {
        return Err(ExportError::Invalid(format!("Tiled maps use one tile size; \"{}\" is {}×{} but \"{}\" is {tw}×{th}", t.name, t.tile_w, t.tile_h, first.name)));
    }
    let (cols, rows) = (sprite.width().div_ceil(tw), sprite.height().div_ceil(th));
    let mut out = Vec::new();

    // Tilesets, with consecutive gid ranges.
    let mut firstgids = Vec::new();
    let mut next_gid = 1u32;
    for ts in &used {
        let name = sanitize(&ts.name);
        let (img, columns) = tileset_image(sprite, ts);
        let png = format!("{name}.png");
        let count = ts.tiles.len();
        let tsj = json!({
            "type": "tileset", "version": VERSION, "name": ts.name, "tilewidth": tw, "tileheight": th, "tilecount": count,
            "columns": columns, "image": png, "imagewidth": img.width(), "imageheight": img.height(), "margin": 0, "spacing": 0,
        });
        let tsx = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tileset version=\"{VERSION}\" name=\"{}\" tilewidth=\"{tw}\" tileheight=\"{th}\" tilecount=\"{count}\" columns=\"{columns}\">\n <image source=\"{png}\" width=\"{}\" height=\"{}\"/>\n</tileset>\n",
            xml(&ts.name),
            img.width(),
            img.height()
        );
        out.push(png_file(&png, &img)?);
        out.push(OutputFile { name: format!("{name}.tsj"), bytes: serde_json::to_vec_pretty(&tsj).expect("json") });
        out.push(OutputFile { name: format!("{name}.tsx"), bytes: tsx.into_bytes() });
        firstgids.push((ts.id, next_gid, name));
        next_gid += count as u32;
    }

    // Layers bottom to top.
    let mut json_layers = Vec::new();
    let mut xml_layers = String::new();
    for (i, l) in s.layers.iter().enumerate() {
        let id = i + 1;
        match l.kind {
            LayerKind::Tilemap { tileset } => {
                let gid0 = firstgids.iter().find(|(t, ..)| *t == tileset).map_or(1, |g| g.1);
                let grid = sprite.tile_grid(l.id, frame);
                let data: Vec<u32> = (0..rows)
                    .flat_map(|r| (0..cols).map(move |c| (c, r)))
                    .map(|(c, r)| grid.and_then(|g| g.get(c, r)).map_or(0, |t| gid0 + t))
                    .collect();
                let csv: Vec<String> = data.chunks(cols as usize).map(|row| row.iter().map(u32::to_string).collect::<Vec<_>>().join(",")).collect();
                let _ = write!(
                    xml_layers,
                    " <layer id=\"{id}\" name=\"{}\" width=\"{cols}\" height=\"{rows}\" opacity=\"{}\" visible=\"{}\">\n  <data encoding=\"csv\">\n{}\n</data>\n </layer>\n",
                    xml(&l.name),
                    l.opacity,
                    l.visible as u8,
                    csv.join(",\n")
                );
                json_layers.push(json!({"id": id, "name": l.name, "type": "tilelayer", "width": cols, "height": rows, "x": 0, "y": 0, "opacity": l.opacity, "visible": l.visible, "data": data}));
            }
            LayerKind::Pixel => {
                let Some(img) = sprite.cel_buffer(l.id, frame).filter(|b| !b.is_empty()) else { continue };
                let png = format!("{base}_{}.png", sanitize(&l.name));
                out.push(png_file(&png, img)?);
                let _ = writeln!(xml_layers, " <imagelayer id=\"{id}\" name=\"{}\" opacity=\"{}\" visible=\"{}\">\n  <image source=\"{png}\"/>\n </imagelayer>", xml(&l.name), l.opacity, l.visible as u8);
                json_layers.push(json!({"id": id, "name": l.name, "type": "imagelayer", "image": png, "x": 0, "y": 0, "opacity": l.opacity, "visible": l.visible}));
            }
        }
    }

    let next_layer = s.layers.len() + 1;
    let tmj = json!({
        "type": "map", "version": VERSION, "orientation": "orthogonal", "renderorder": "right-down", "infinite": false,
        "width": cols, "height": rows, "tilewidth": tw, "tileheight": th, "nextlayerid": next_layer, "nextobjectid": 1,
        "layers": json_layers,
        "tilesets": firstgids.iter().map(|(_, gid, name)| json!({"firstgid": gid, "source": format!("{name}.tsj")})).collect::<Vec<_>>(),
    });
    let tilesets_xml: String = firstgids.iter().map(|(_, gid, name)| format!(" <tileset firstgid=\"{gid}\" source=\"{name}.tsx\"/>\n")).collect();
    let tmx = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<map version=\"{VERSION}\" orientation=\"orthogonal\" renderorder=\"right-down\" width=\"{cols}\" height=\"{rows}\" tilewidth=\"{tw}\" tileheight=\"{th}\" infinite=\"0\" nextlayerid=\"{next_layer}\" nextobjectid=\"1\">\n{tilesets_xml}{xml_layers}</map>\n"
    );
    out.push(OutputFile { name: format!("{base}.tmj"), bytes: serde_json::to_vec_pretty(&tmj).expect("json") });
    out.push(OutputFile { name: format!("{base}.tmx"), bytes: tmx.into_bytes() });
    Ok(out)
}

/// Godot 4 TileSet resource for one tileset (atlas source over its PNG).
pub fn godot_tileset(sprite: &Sprite, ts: &Tileset, png_res_path: &str) -> String {
    let (_, cols) = tileset_image(sprite, ts);
    let mut tiles = String::new();
    for i in 0..ts.tiles.len() as u32 {
        let _ = writeln!(tiles, "{}:{}/0 = 0", i % cols, i / cols);
    }
    format!(
        "[gd_resource type=\"TileSet\" load_steps=3 format=3]\n\n[ext_resource type=\"Texture2D\" path=\"{png_res_path}\" id=\"1_tiles\"]\n\n[sub_resource type=\"TileSetAtlasSource\" id=\"atlas\"]\ntexture = ExtResource(\"1_tiles\")\ntexture_region_size = Vector2i({}, {})\n{tiles}\n[resource]\ntile_size = Vector2i({}, {})\nsources/0 = SubResource(\"atlas\")\n",
        ts.tile_w, ts.tile_h, ts.tile_w, ts.tile_h
    )
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gp_core::{Document, Owner, Rgba};

    fn map_sprite() -> Sprite {
        let mut d = Document::new(8, 4);
        let ts = d.add_tileset(Owner::User, "Ground & <Rock>", 4, 4).unwrap();
        d.add_tiles(Owner::User, ts, vec![PixelBuffer::filled(4, 4, Rgba::BLACK), PixelBuffer::filled(4, 4, Rgba::WHITE)]).unwrap();
        let map = d.add_tilemap_layer(Owner::User, "Map", ts, None).unwrap();
        let f = d.frame_id(0).unwrap();
        d.set_tiles(Owner::User, map, f, &[(1, 0, Some(1))]).unwrap();
        let px = d.structure().layers[0].id;
        d.paint(Owner::User, px, f, &[(0, 0)], Rgba::BLACK).unwrap();
        d.sprite
    }

    #[test]
    fn tiled_files_have_gids_and_image_layers() {
        let s = map_sprite();
        let files = files(&s, s.structure.frames[0].id, "level").unwrap();
        let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Ground____Rock_.png", "Ground____Rock_.tsj", "Ground____Rock_.tsx", "level_Layer_1.png", "level.tmj", "level.tmx"]);
        let tmj: serde_json::Value = serde_json::from_slice(&files[4].bytes).unwrap();
        assert_eq!(tmj["layers"][1]["data"], json!([0, 2]), "tile 1 → gid 2");
        assert_eq!(tmj["layers"][0]["type"], "imagelayer");
        let tmx = String::from_utf8(files[5].bytes.clone()).unwrap();
        assert!(tmx.contains("<data encoding=\"csv\">\n0,2\n</data>"), "{tmx}");
        let tsx = String::from_utf8(files[2].bytes.clone()).unwrap();
        assert!(tsx.contains("name=\"Ground &amp; &lt;Rock&gt;\""));
    }

    #[test]
    fn godot_tileset_lists_atlas_tiles() {
        let s = map_sprite();
        let t = godot_tileset(&s, &s.structure.tilesets[0], "res://ground.png");
        assert!(t.contains("tile_size = Vector2i(4, 4)") && t.contains("0:0/0 = 0") && t.contains("1:0/0 = 0"));
    }

    #[test]
    fn no_tilemap_is_a_clear_error() {
        let s = Document::new(4, 4).sprite;
        assert!(files(&s, s.structure.frames[0].id, "x").unwrap_err().to_string().contains("no tilemap"));
    }
}
