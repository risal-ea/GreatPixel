use crate::{
    Rgba,
    buffer::PixelBuffer,
    palette::Palette,
    tiles::{TileGrid, Tileset},
};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashMap};

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub struct $name(pub u32);
    };
}
id_type!(LayerId);
id_type!(FrameId);
id_type!(CelDataId);
id_type!(TilesetId);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerKind {
    #[default]
    Pixel,
    /// Cels are tile grids drawn from this tileset.
    Tilemap { tileset: TilesetId },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub opacity: f32,
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default)]
    pub kind: LayerKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub id: FrameId,
    pub duration_ms: u32,
}

/// Links a (layer, frame) slot to pixel data. Linked cels share a `data` id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cel {
    pub layer: LayerId,
    pub frame: FrameId,
    pub data: CelDataId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagDirection {
    #[default]
    Forward,
    Reverse,
    PingPong,
}

/// A named frame range — one game animation such as "walk" or "idle".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    /// Inclusive frame indices.
    pub from: usize,
    pub to: usize,
    pub direction: TagDirection,
    pub color: crate::Rgba,
}

/// Everything about a sprite except raw pixel data. Small enough to snapshot for undo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Structure {
    pub width: u32,
    pub height: u32,
    pub palette: Palette,
    /// Bottom-to-top draw order.
    pub layers: Vec<Layer>,
    pub frames: Vec<Frame>,
    pub cels: Vec<Cel>,
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub tilesets: Vec<Tileset>,
}

impl Structure {
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }

    pub fn tileset(&self, id: TilesetId) -> Option<&Tileset> {
        self.tilesets.iter().find(|t| t.id == id)
    }

    pub fn tileset_mut(&mut self, id: TilesetId) -> Option<&mut Tileset> {
        self.tilesets.iter_mut().find(|t| t.id == id)
    }

    /// The tileset a tilemap layer draws from.
    pub fn layer_tileset(&self, layer: LayerId) -> Option<&Tileset> {
        match self.layer(layer)?.kind {
            LayerKind::Tilemap { tileset } => self.tileset(tileset),
            LayerKind::Pixel => None,
        }
    }

    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    pub fn frame_index(&self, id: FrameId) -> Option<usize> {
        self.frames.iter().position(|f| f.id == id)
    }

    pub fn cel(&self, layer: LayerId, frame: FrameId) -> Option<&Cel> {
        self.cels.iter().find(|c| c.layer == layer && c.frame == frame)
    }

    pub fn remove_cel(&mut self, layer: LayerId, frame: FrameId) {
        self.cels.retain(|c| !(c.layer == layer && c.frame == frame));
    }

    pub fn set_cel(&mut self, layer: LayerId, frame: FrameId, data: CelDataId) {
        self.remove_cel(layer, frame);
        self.cels.push(Cel { layer, frame, data });
    }

    /// Number of cels referencing a data block (>1 means linked).
    pub fn link_count(&self, data: CelDataId) -> usize {
        self.cels.iter().filter(|c| c.data == data).count()
    }
}

/// A sprite document: structure plus the pixel data it references.
/// Pixel data blocks are never deleted while editing (undo may need them); `purge_unused` runs on save.
#[derive(Clone, Debug)]
pub struct Sprite {
    pub structure: Structure,
    /// Pixel cels and tileset tiles.
    pub cel_data: HashMap<CelDataId, PixelBuffer>,
    /// Tilemap cels.
    pub tile_data: HashMap<CelDataId, TileGrid>,
    next_id: u32,
}

impl Sprite {
    pub fn new(width: u32, height: u32) -> Self {
        let mut s = Self {
            structure: Structure {
                width,
                height,
                palette: Palette::default(),
                layers: Vec::new(),
                frames: Vec::new(),
                cels: Vec::new(),
                tags: Vec::new(),
                tilesets: Vec::new(),
            },
            cel_data: HashMap::new(),
            tile_data: HashMap::new(),
            next_id: 1,
        };
        let layer = LayerId(s.alloc_id());
        s.structure.layers.push(Layer::new(layer, "Layer 1"));
        let frame = FrameId(s.alloc_id());
        s.structure.frames.push(Frame { id: frame, duration_ms: 100 });
        s
    }

    /// Rebuilds a sprite from loaded parts.
    pub fn from_parts(structure: Structure, cel_data: HashMap<CelDataId, PixelBuffer>, tile_data: HashMap<CelDataId, TileGrid>) -> Self {
        let max_id = structure
            .layers
            .iter()
            .map(|l| l.id.0)
            .chain(structure.frames.iter().map(|f| f.id.0))
            .chain(structure.tilesets.iter().map(|t| t.id.0))
            .chain(cel_data.keys().chain(tile_data.keys()).map(|k| k.0))
            .max()
            .unwrap_or(0);
        Self { structure, cel_data, tile_data, next_id: max_id + 1 }
    }

    pub fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn width(&self) -> u32 {
        self.structure.width
    }

    pub fn height(&self) -> u32 {
        self.structure.height
    }

    /// Stores a new pixel block and returns its id.
    pub fn add_data(&mut self, buf: PixelBuffer) -> CelDataId {
        let id = CelDataId(self.alloc_id());
        self.cel_data.insert(id, buf);
        id
    }

    pub fn cel_buffer(&self, layer: LayerId, frame: FrameId) -> Option<&PixelBuffer> {
        let cel = self.structure.cel(layer, frame)?;
        self.cel_data.get(&cel.data)
    }

    pub fn tile_grid(&self, layer: LayerId, frame: FrameId) -> Option<&TileGrid> {
        let cel = self.structure.cel(layer, frame)?;
        self.tile_data.get(&cel.data)
    }

    /// Pixels of tile `index` in a tileset.
    pub fn tile(&self, tileset: &Tileset, index: u32) -> Option<&PixelBuffer> {
        tileset.tiles.get(index as usize).and_then(|d| self.cel_data.get(d))
    }

    /// What a layer shows in a frame: the pixel cel, or the tilemap rendered to pixels.
    pub fn layer_image(&self, layer: &Layer, frame: FrameId) -> Option<Cow<'_, PixelBuffer>> {
        match layer.kind {
            LayerKind::Pixel => self.cel_buffer(layer.id, frame).map(Cow::Borrowed),
            LayerKind::Tilemap { tileset } => {
                let (grid, ts) = (self.tile_grid(layer.id, frame)?, self.structure.tileset(tileset)?);
                Some(Cow::Owned(grid.render(self.width(), self.height(), ts.tile_w, ts.tile_h, |i| self.tile(ts, i))))
            }
        }
    }

    /// One pixel of a layer, without rendering a whole tilemap.
    pub fn layer_pixel(&self, layer: &Layer, frame: FrameId, x: i32, y: i32) -> Option<Rgba> {
        match layer.kind {
            LayerKind::Pixel => self.cel_buffer(layer.id, frame)?.get(x, y),
            LayerKind::Tilemap { tileset } => {
                let (grid, ts) = (self.tile_grid(layer.id, frame)?, self.structure.tileset(tileset)?);
                grid.pixel(x, y, ts.tile_w, ts.tile_h, |i| self.tile(ts, i))
            }
        }
    }

    /// Copies a cel's data (pixels or tiles) under a new id.
    pub fn duplicate_data(&mut self, id: CelDataId) -> Option<CelDataId> {
        let new = CelDataId(self.alloc_id());
        if let Some(b) = self.cel_data.get(&id).cloned() {
            self.cel_data.insert(new, b);
        } else {
            let g = self.tile_data.get(&id).cloned()?;
            self.tile_data.insert(new, g);
        }
        Some(new)
    }

    /// Whether a cel's data has any content (non-transparent pixels or placed tiles).
    pub fn data_has_content(&self, id: CelDataId) -> bool {
        self.cel_data.get(&id).is_some_and(|b| !b.is_empty()) || self.tile_data.get(&id).is_some_and(|g| !g.is_empty())
    }

    /// Drops data nothing references (cels and tileset tiles). Run before saving.
    pub fn purge_unused(&mut self) {
        let s = &self.structure;
        let used: std::collections::HashSet<_> = s.cels.iter().map(|c| c.data).chain(s.tilesets.iter().flat_map(|t| t.tiles.iter().copied())).collect();
        self.cel_data.retain(|k, _| used.contains(k));
        self.tile_data.retain(|k, _| used.contains(k));
    }
}

impl Layer {
    pub fn new(id: LayerId, name: impl Into<String>) -> Self {
        Self { id, name: name.into(), visible: true, locked: false, opacity: 1.0, blend: BlendMode::Normal, kind: LayerKind::Pixel }
    }
}
