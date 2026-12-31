//! Everything except the window: readers for each source, the light rules, the clock
//! format and the copy prompt. The binary in main.rs only draws what these return, so
//! integration tests in tests/ can drive the same code.

#![forbid(unsafe_code)]

pub mod chatgpt;
pub mod claude;
pub mod config;
pub mod demo;
pub mod grok;
pub mod launchd;
pub mod model;
pub mod prompt;
pub mod timefmt;
