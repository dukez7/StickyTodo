use crate::date::Date;
use crate::layout::{self, HEADER, Hit, Layout, Rect, View};
use crate::render::{Frame, Renderer};
use crate::store::Data;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

thread_local! {
    // Win32 re-enters wndproc from calls made while this is borrowed; such messages get default handling.
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static FOLDED: Cell<bool> = const { Cell::new(false) };
}

struct App {
    hwnd: HWND,
    path: PathBuf,
    data: Data,
    view: View,
    layout: Layout,
    renderer: Renderer,
    mouse: Option<(f32, f32)>,
    /// Height the window was last given, in pixels; differs after a manual resize
    fitted: i32,
    /// Shown in a message box once APP is no longer borrowed
    message: Option<String>,
}

fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut rc);
    }
    rc
}

fn work_area(hwnd: HWND) -> (i32, i32, i32, i32) {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    let r = info.rcWork;
    (r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn point(lp: LPARAM) -> (i32, i32) {
    (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32)
}

pub fn report(hwnd: Option<HWND>, text: &str) {
    unsafe {
        MessageBoxW(hwnd, &HSTRING::from(text), w!("StickyTodo"), MB_OK | MB_ICONERROR);
    }
}

pub fn run(path: PathBuf) -> Result<()> {
    let data = match Data::load(&path) {
        Ok(data) => data,
        Err(e) => {
            report(None, &format!("Không đọc được danh sách việc.\n{}\n{e}", path.display()));
            return Ok(());
        }
    };
    unsafe {
        let class = w!("StickyTodo");
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        });
        let (x, y) = data.settings.pos.unwrap_or_default();
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!("StickyTodo"), WS_POPUP | WS_CLIPCHILDREN,
            x, y, 320, 420, None, None, Some(instance.into()), None)?;
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, size_of_val(&round) as u32);

        let today = Date::today();
        let view = View { today, selected: today, month: (today.y, today.m), calendar: false, form: false, scroll: 0.0, hold: None };
        let renderer = Renderer::new(hwnd)?;
        let layout = layout::build(&data, &view, (320.0, 420.0), &|_, _, _, _| 0.0);
        let mut app = App { hwnd, path, data, view, layout, renderer, mouse: None, fitted: 0, message: None };
        if app.data.settings.pos.is_none() {
            let (left, top, width, _) = work_area(hwnd);
            let s = scale(hwnd);
            app.data.settings.pos = Some((left + width - ((app.data.settings.size.0 + 20.0) * s) as i32, top + (20.0 * s) as i32));
        }
        app.pin();
        app.refresh();
        APP.set(Some(app));
        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

impl App {
    fn client_size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let s = scale(self.hwnd);
        (rc.right as f32 / s, rc.bottom as f32 / s)
    }

    fn build(&self, size: (f32, f32)) -> Layout {
        layout::build(&self.data, &self.view, size, &|t, done, detail, w| self.renderer.measure(t, done, detail, w))
    }

    fn relayout(&mut self) {
        self.layout = self.build(self.client_size());
        self.view.scroll = self.layout.scroll;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Sizes the window for what is open, growing past the user's own size only while needed.
    fn refresh(&mut self) {
        let settings = &self.data.settings;
        FOLDED.set(settings.folded);
        let s = scale(self.hwnd);
        let work = work_area(self.hwnd);
        let wanted = self.build(settings.size).wanted_height;
        let height = if settings.folded { HEADER } else { settings.size.1.max(wanted) };
        let (w, h) = ((settings.size.0 * s).round() as i32, ((height * s).round() as i32).min(work.3));
        let (x, y) = settings.pos.unwrap_or_default();
        let (x, y) = layout::clamp_to_work_area((x, y, w, h), work);
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        self.fitted = h;
        self.relayout();
    }

    fn pin(&self) {
        let after = if self.data.settings.pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    fn save(&mut self) {
        if let Err(e) = self.data.save(&self.path) {
            self.message = Some(format!("Không lưu được danh sách việc. Thay đổi vẫn còn cho tới khi bạn thoát app.\n{}\n{e}", self.path.display()));
        }
    }

    fn moved(&mut self) {
        let rc = window_rect(self.hwnd);
        let s = scale(self.hwnd);
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        self.data.settings.pos = Some((rc.left, rc.top));
        self.data.settings.size.0 = w as f32 / s;
        if h != self.fitted && !self.data.settings.folded {
            self.data.settings.size.1 = h as f32 / s;
        }
        self.save();
    }

    fn hit_test(&self, screen: (i32, i32)) -> u32 {
        let rc = window_rect(self.hwnd);
        let s = scale(self.hwnd);
        let edge = (6.0 * s) as i32;
        let left = screen.0 < rc.left + edge;
        let right = screen.0 >= rc.right - edge;
        let folded = self.data.settings.folded;
        let top = !folded && screen.1 < rc.top + edge;
        let bottom = !folded && screen.1 >= rc.bottom - edge;
        match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => {
                let (x, y) = ((screen.0 - rc.left) as f32 / s, (screen.1 - rc.top) as f32 / s);
                if y < HEADER && self.layout.hit(x, y).is_none() { HTCAPTION } else { HTCLIENT }
            }
        }
    }

    fn paint(&mut self) {
        let frame = Frame {
            data: &self.data,
            view: &self.view,
            layout: &self.layout,
            mouse: self.mouse,
            focus: None,
            strike: None,
            form_error: "",
        };
        if self.renderer.draw(&frame).is_err() {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    /// Returns None for messages that need default handling.
    fn handle(&mut self, msg: u32, _wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => {
                unsafe {
                    let _ = ValidateRect(Some(self.hwnd), None);
                }
                self.paint();
            }
            WM_SIZE => self.relayout(),
            WM_NCHITTEST => return Some(LRESULT(self.hit_test(point(lp)) as isize)),
            WM_EXITSIZEMOVE => self.moved(),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_GETMINMAXINFO => {
            let s = scale(hwnd);
            let min = if FOLDED.get() { HEADER } else { 200.0 };
            let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize = POINT { x: (280.0 * s) as i32, y: (min * s).round() as i32 };
            return LRESULT(0);
        }
        WM_DPICHANGED => unsafe {
            let r = *(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        },
        WM_DESTROY => unsafe {
            PostQuitMessage(0);
            return LRESULT(0);
        },
        _ => {}
    }
    let (handled, message) = APP.with(|app| match app.try_borrow_mut().as_deref_mut() {
        Ok(Some(app)) => (app.handle(msg, wp, lp), app.message.take()),
        _ => (None, None),
    });
    if let Some(text) = message {
        report(Some(hwnd), &text);
    }
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wp, lp) })
}
