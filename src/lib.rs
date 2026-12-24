//! SplashOS Terminal. libghostty-vt reads what programs write and keeps the
//! screen; the rest is GTK.

pub const APP_ID: &str = "com.splashos.Terminal";

pub mod args;
pub mod boxes;
pub mod gui;
pub mod keys;
pub mod links;
pub mod palettes;
pub mod preferences;
pub mod pty;
pub mod search;
pub mod settings;
pub mod tab;
pub mod term;
pub mod view;

pub use splash_ui as ui;
