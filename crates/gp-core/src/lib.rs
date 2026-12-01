//! GreatPixel core: document model, pixel operations, undo history and file IO.
//! No GUI and no async — everything here is deterministic and unit-tested.

pub mod anim;
pub mod buffer;
pub mod color;
pub mod composite;
pub mod document;
pub mod history;
pub mod io;
pub mod palette;
pub mod raster;
pub mod sprite;
pub mod tiles;
pub mod transform;

pub use buffer::{PixelBuffer, Rect};
pub use color::Rgba;
pub use document::{Document, EditError, EditResult, RevertReport};
pub use history::Owner;
pub use palette::Palette;
pub use sprite::{Cel, CelDataId, Frame, FrameId, Layer, LayerId, LayerKind, Sprite, Structure, Tag, TagDirection, TilesetId};
pub use tiles::{TileGrid, Tileset};
