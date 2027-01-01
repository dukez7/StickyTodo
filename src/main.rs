mod app;
mod date;
mod form;
mod layout;
mod render;
mod store;

use std::path::PathBuf;

fn main() {
    let Some(dir) = std::env::var_os("LOCALAPPDATA") else {
        return app::report(None, "Không tìm thấy thư mục dữ liệu của Windows (LOCALAPPDATA).");
    };
    if let Err(e) = app::run(PathBuf::from(dir).join("StickyTodo").join("data.json")) {
        app::report(None, &format!("StickyTodo không khởi động được.\n{e}"));
    }
}
