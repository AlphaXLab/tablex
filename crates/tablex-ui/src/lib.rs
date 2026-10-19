//! Thin egui shell. Every database call goes through [`tablex_engine::EngineHandle`].

#![forbid(unsafe_code)]

mod app;
mod highlight;
mod theme;

pub use app::TableXApp;
