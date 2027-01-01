#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod date;
mod form;
mod import;
mod layout;
mod look;
mod render;
mod steps;
mod store;
mod tray;

use std::path::PathBuf;

fn main() {
    let startup = std::env::args().any(|a| a == autostart::STARTUP_FLAG);
    let Some(_instance) = app::claim_instance(startup) else { return };
    let Some(dir) = std::env::var_os("LOCALAPPDATA") else {
        return app::report(None, "Không tìm thấy thư mục dữ liệu của Windows (LOCALAPPDATA).");
    };
    if let Err(e) = app::run(PathBuf::from(dir).join("StickyTodo").join("data.json"), startup) {
        app::report(None, &format!("StickyTodo không khởi động được.\n{e}"));
    }
}
