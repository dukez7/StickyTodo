use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, Result, w};

pub const STARTUP_FLAG: &str = "--startup";

pub fn set(enabled: bool) -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let (key, name) = (w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), w!("StickyTodo"));
    unsafe {
        if enabled {
            let exe = std::env::current_exe()?;
            let command = HSTRING::from(format!("\"{}\" {STARTUP_FLAG}", exe.display()));
            let bytes = (command.len() as u32 + 1) * 2;
            RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(command.as_ptr() as *const _), bytes).ok()
        } else {
            match RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name) {
                ERROR_FILE_NOT_FOUND => Ok(()),
                other => other.ok(),
            }
        }
    }
}
