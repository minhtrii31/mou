//! The pure part of mou. Nothing here calls macOS, starts threads, or reads a clock; the caller passes
//! the time in, so every behavior can be tested with made-up time and events.

pub mod action;
pub mod config;
pub mod curve;
pub mod engine;
pub mod hidpp;
pub mod ideas;
pub mod import;
pub mod keys;
pub mod resolve;
pub mod text;
pub mod trigger;
pub mod types;
pub mod wheel;
