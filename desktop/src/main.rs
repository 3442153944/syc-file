#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod app;
mod auth;
mod avatar;
mod diagnostics;
mod hotkey;
mod library;
mod nodes;
mod panels;
mod profile;
mod shell_menu;
mod table;
mod tray;
mod update;
mod views;
mod websocket;

use app::{branding, context, lifecycle, settings, shell, time_format, windows};
use diagnostics::log_window;
use library::quick_paste;
use views::{about, dashboard, menu, model};

slint::include_modules!();

fn main() -> Result<(), Box<dyn std::error::Error>> {
    lifecycle::run()
}
