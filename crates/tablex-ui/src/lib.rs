//! Thin egui shell. Every database call goes through [`tablex_engine::EngineHandle`].

#![forbid(unsafe_code)]

mod app;
mod grid;
mod highlight;
mod icons;
mod temporal;
mod theme;
mod widgets;

pub use app::TableXApp;
