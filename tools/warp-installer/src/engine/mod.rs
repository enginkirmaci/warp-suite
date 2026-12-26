//! The delivery engine behind `warp-installer`.
//!
//! The engine owns the suite's development setup, changed-app builds, package
//! assembly, the team channel and managed installs. App repositories keep only
//! their source, version, app manifest and real packaging assets; the rules
//! that used to be copied into shell and PowerShell scripts live here.

pub mod build;
pub mod channel;
pub mod cli;
pub mod config;
pub mod facts;
pub mod git;
pub mod install;
pub mod package;
pub mod packages;
pub mod plugins;
pub mod running;
pub mod setup;
pub mod suite;
pub mod support;
