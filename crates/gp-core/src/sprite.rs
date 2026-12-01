use crate::{buffer::PixelBuffer, palette::Palette};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub struct $name(pub u32);
    };
}
id_type!(LayerId);
id_type!(FrameId);
id_type!(CelDataId);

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
}

impl Structure {
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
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
    pub cel_data: HashMap<CelDataId, PixelBuffer>,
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
            },
            cel_data: HashMap::new(),
            next_id: 1,
        };
        let layer = LayerId(s.alloc_id());
        s.structure.layers.push(Layer::new(layer, "Layer 1"));
        let frame = FrameId(s.alloc_id());
        s.structure.frames.push(Frame { id: frame, duration_ms: 100 });
        s
    }

    /// Rebuilds a sprite from loaded parts.
    pub fn from_parts(structure: Structure, cel_data: HashMap<CelDataId, PixelBuffer>) -> Self {
        let max_id = structure
            .layers
            .iter()
            .map(|l| l.id.0)
            .chain(structure.frames.iter().map(|f| f.id.0))
            .chain(cel_data.keys().map(|k| k.0))
            .max()
            .unwrap_or(0);
        Self { structure, cel_data, next_id: max_id + 1 }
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

    pub fn purge_unused(&mut self) {
        let used: std::collections::HashSet<_> = self.structure.cels.iter().map(|c| c.data).collect();
        self.cel_data.retain(|k, _| used.contains(k));
    }
}

impl Layer {
    pub fn new(id: LayerId, name: impl Into<String>) -> Self {
        Self { id, name: name.into(), visible: true, locked: false, opacity: 1.0, blend: BlendMode::Normal }
    }
}
