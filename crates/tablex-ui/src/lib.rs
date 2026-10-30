//! Thin egui shell. Every database call goes through [`tablex_engine::EngineHandle`].

#![forbid(unsafe_code)]

mod app;
mod edit_keys;
mod grid;
mod highlight;
mod icons;
mod temporal;
pub mod theme;
mod value_menu;
mod widgets;

pub use app::TableXApp;
