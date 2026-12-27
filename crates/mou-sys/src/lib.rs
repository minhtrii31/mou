//! Everything mou asks of macOS, behind safe functions. This is the only crate with `unsafe` code.
//!
//! Rules kept in every module:
//! - a panic never crosses a C callback ([`guard`]);
//! - private functions are looked up at run time, and a missing one only turns off its feature
//!   ([`private`]);
//! - objects from "Copy" and "Create" functions are owned by [`objc2_core_foundation::CFRetained`].

pub mod app;
pub mod ax;
pub mod battery;
pub mod cf;
pub mod display;
pub mod event;
pub mod exchange;
mod ffi;
pub mod guard;
pub mod hid;
pub mod hotkey;
pub mod keymap;
pub mod login;
pub mod permission;
pub mod post;
pub mod prefs;
pub mod private;
pub mod rawhid;
pub mod rehearse;
pub mod runloop;
pub mod signal;
pub mod spaces;
mod symbols;
pub mod tap;
pub mod time;
pub mod ui;
pub mod watch;
pub mod window;

pub use objc2::MainThreadMarker;
