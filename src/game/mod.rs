//! Authoritative, transport-independent game rules and in-process session runtime.
//!
//! Discord handlers call this module; game state never depends on Serenity types.

mod engine;
mod model;
mod runtime;

pub use engine::{GameAction, GameError, MoveDirection};
pub use model::{GameDefinition, GameKind, GamePhase, GameSession, SessionSnapshot};
pub use runtime::{
    GameRuntime, GameRuntimeError, MAX_PRIVATE_EXPORT_BYTES, SessionDataExport,
    SessionDataExportRecord, SessionDataInventory,
};
