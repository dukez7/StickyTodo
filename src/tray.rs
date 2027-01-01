use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

/// Sent by the shell; the low word of lParam is the event, wParam the screen position.
pub const MESSAGE: u32 = WM_APP + 1;

/// NIN_KEYSELECT, which the windows crate lacks: the icon was activated from the keyboard
pub const KEY_SELECT: u32 = NIN_SELECT | 1;

pub struct Tray {
    data: NOTIFYICONDATAW,
    tip: String,
}

impl Tray {
    pub fn new(hwnd: HWND, instance: HINSTANCE) -> Result<Tray> {
        let icon = unsafe {
            let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            LoadImageW(Some(instance), w!("#1"), IMAGE_ICON, w, h, LR_DEFAULTCOLOR)?
        };
        let data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: MESSAGE,
            hIcon: HICON(icon.0),
            ..Default::default()
        };
        Ok(Tray { data, tip: String::new() })
    }

    /// Fails harmlessly while the taskbar is not up yet; it announces itself with TaskbarCreated.
    pub fn add(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &self.data);
            self.data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &self.data);
        }
    }

    pub fn set_tip(&mut self, tip: String) {
        if tip == self.tip {
            return;
        }
        let mut text = [0u16; 128];
        for (to, from) in text[..127].iter_mut().zip(tip.encode_utf16()) {
            *to = from;
        }
        self.data.szTip = text;
        self.tip = tip;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}
