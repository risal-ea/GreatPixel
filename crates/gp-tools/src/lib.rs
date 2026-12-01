//! The editing API shared by every automated caller: MCP agents, the built-in chat (M4) and tests.
//!
//! Each tool is defined once — name, description, JSON schema (derived from its argument struct)
//! and handler. Every call runs as one undo entry attributed to the caller's [`Owner`], and
//! locked layers are read-only. Frames are 1-based to match the editor's timeline.

pub mod encode;
mod tools;

use gp_core::{Document, EditError, Owner};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::OnceLock;

/// How to use these tools well. Shared by every agent surface (MCP instructions, chat system prompt).
pub const AGENT_GUIDE: &str = "GreatPixel is a pixel art and animation editor; the user watches your edits live and can pause, \
reject or undo them. Start with get_document_info. Draw sprites with draw_grid (one character per pixel, legend from the \
palette; add colors with add_palette_colors first). Check your work with view_canvas. Frames are 1-based. Locked layers are \
read-only. If a call says you were stopped, stop.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    /// Never changes the document.
    Read,
    Edit,
}

/// Pixels an edit touched, in drawing order, so the editor can replay it stroke by stroke.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effect {
    /// 0-based frame index.
    pub frame: usize,
    pub pixels: Vec<(i32, i32)>,
}

#[derive(Clone, Debug, Default)]
pub struct ToolOutput {
    pub text: String,
    pub image_png: Option<Vec<u8>>,
    pub effect: Option<Effect>,
}

impl ToolOutput {
    pub fn text(t: impl Into<String>) -> Self {
        Self { text: t.into(), ..Default::default() }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("unknown tool \"{0}\"")]
    UnknownTool(String),
    #[error("invalid arguments: {0}")]
    BadArgs(String),
    #[error(transparent)]
    Edit(#[from] EditError),
}

pub type ToolResult = Result<ToolOutput, ToolError>;

/// What a handler gets: the document and who is calling.
pub struct Ctx<'a> {
    pub doc: &'a mut Document,
    pub owner: Owner,
}

type Handler = Box<dyn Fn(&mut Ctx, Value) -> ToolResult + Send + Sync>;

pub struct ToolSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub kind: ToolKind,
    /// JSON Schema of the arguments object.
    pub schema: Value,
    handler: Handler,
}

/// Defines a tool from a typed handler; the schema comes from the argument type.
fn tool<A: DeserializeOwned + schemars::JsonSchema + 'static>(
    name: &'static str,
    title: &'static str,
    kind: ToolKind,
    description: &'static str,
    f: fn(&mut Ctx, A) -> ToolResult,
) -> ToolSpec {
    let schema = serde_json::to_value(schemars::schema_for!(A)).expect("schemas serialize");
    let handler: Handler = Box::new(move |ctx, v| {
        let v = if v.is_null() { Value::Object(Default::default()) } else { v };
        f(ctx, serde_json::from_value(v).map_err(|e| ToolError::BadArgs(e.to_string()))?)
    });
    ToolSpec { name, title, description, kind, schema, handler }
}

/// Every tool, in a stable order.
pub fn specs() -> &'static [ToolSpec] {
    static SPECS: OnceLock<Vec<ToolSpec>> = OnceLock::new();
    SPECS.get_or_init(tools::all)
}

pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    specs().iter().find(|s| s.name == name)
}

/// Runs a tool as one undo step owned by `owner`.
pub fn call(doc: &mut Document, owner: Owner, name: &str, args: Value) -> ToolResult {
    let spec = spec(name).ok_or_else(|| ToolError::UnknownTool(name.into()))?;
    doc.begin(owner, spec.title);
    let result = (spec.handler)(&mut Ctx { doc, owner }, args);
    doc.commit();
    result
}
