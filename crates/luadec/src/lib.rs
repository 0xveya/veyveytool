//! A Lua 5.0 decompiler for FromSoftware AI scripts (Demon's Souls, Dark
//! Souls, Dark Souls Remastered), in the spirit of DSLuaDecompiler.
//!
//! Each function becomes a control-flow [`Graph`] whose blocks carry
//! reconstructed statements; the graph is drawn as a flowchart by the
//! inspector and structured into readable pseudo-Lua by [`Graph::source`].
//! Calls that queue attacks (`AddSubGoal(GOAL_..., life, 3000, ...)`) are
//! collected as [`Attack`]s so they can link to animations and notes.
pub mod chunk;
mod decompile;
pub mod lua;
pub mod op;
mod simd;

pub use chunk::{Chunk, Constant, Function};
pub use decompile::{Attack, Block, Edge, Exit, FunctionView, Graph, Stmt};

/// Parse and decompile a whole chunk: every function, depth first.
pub fn decompile_chunk(data: &[u8]) -> anyhow::Result<Vec<FunctionView>> {
    let chunk = chunk::parse(data)?;
    decompile::all(&chunk)
}
