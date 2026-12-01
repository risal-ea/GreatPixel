//! Built-in AI chat: provider adapters (Claude via the Anthropic Messages API, any OpenAI-compatible
//! server) and the agent loop. Tool calls go through the same live session engine as MCP agents,
//! so playback, pause, approval and undo-session work identically.

pub mod agent;
pub mod anthropic;
pub mod model;
pub mod openai;
pub mod pricing;
pub mod secrets;
mod sse;

pub use agent::{AgentEvent, Finish, run_agent};
pub use model::{AiError, Block, Message, Provider, Role, StopReason, StreamEvent, ToolDef, Turn, TurnRequest, Usage};
