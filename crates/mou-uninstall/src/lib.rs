//! Removes mou completely, and nothing else.
#![forbid(unsafe_code)]

pub mod outside;
pub mod plan;
pub mod remove;
pub mod run;
pub mod system;

pub const BUNDLE_ID: &str = "local.mou.app";
/// The program inside of the app, and with it the name of crash reports.
pub const PROGRAM: &str = "mou";
pub const HELPER: &str = "mou-uninstall";
