//! Library entry point for the shared Rust solver and its C ABI.

pub mod bitset;
pub mod cli;
pub mod geom;
pub mod json;
pub mod model;
pub mod parse;
pub mod render;
pub mod solve;

mod ffi;
