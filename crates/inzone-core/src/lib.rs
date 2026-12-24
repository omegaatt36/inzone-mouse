//! Protocol types for the Sony INZONE Mouse-A.
//!
//! This crate does no IO. It holds the values the mouse understands and the
//! code that turns them into report bytes and back, so every rule here can be
//! unit tested without a device. See `docs/protocol.md` for the wire format.

pub mod backup;
pub mod capture;
pub mod frame;
pub mod ids;
pub mod left_click;
pub mod profile;
pub mod read;
pub mod settings;
pub mod write;
