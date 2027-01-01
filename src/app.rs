use crate::autostart;
use crate::date::{Date, add_months, ms_to_midnight, rollover};
use crate::form::{Form, edit_colors};
use crate::import::Import;
use crate::layout::{self, HEADER, Hit, Layout, Rect, View};
use crate::look::{Colors, THEMES, palette};
use crate::render::{Frame, Renderer};
use crate::steps::{self, Block};
use crate::tray::{self, Tray};
use crate::store::{Data, Settings};
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

thread_local! {
    // Win32 re-enters wndproc from calls made while this is borrowed; such messages get default handling.
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static FOLDED: Cell<bool> = const { Cell::new(false) };
    static COLORS: Cell<Colors> = const { Cell::new(THEMES[0].1) };
    static EDIT_BRUSH: Cell<(u32, HBRUSH)> = const { Cell::new((0, HBRUSH(std::ptr::null_mut()))) };
}

const TICK_TIMER: usize = 1;
const DAY_TIMER: usize = 2;
const COPY_TIMER: usize = 3;
const CLASS: PCWSTR = w!("StickyTodo");
const STRIKE: Duration = Duration::from_millis(300);
const HOLD: Duration = Duration::from_millis(450);

#[derive(Clone, Copy)]
enum Command {
    Settings = 1,
    Fold,
    Autostart,
    ClearDone,
    Hide,
    Show,
    Quit,
}

struct App {
    hwnd: HWND,
    path: PathBuf,
    data: Data,
    view: View,
    layout: Layout,
    renderer: Renderer,
    form: Option<Form>,
    form_error: &'static str,
    mouse: Option<(f32, f32)>,
    pressed: Option<Hit>,
    /// Keyboard focus; a mouse click clears it
    focus: Option<Hit>,
    ticked: Option<(u64, Instant)>,
    copied: Option<Hit>,
    /// Screen position of the menu to open
    wants_menu: Option<(i32, i32)>,
    wants_file: bool,
    /// Settings color to choose: 0 paper, 1 text, 2 accent
    wants_color: Option<usize>,
    tips: HWND,
    /// Button and text the tooltip is set up for
    tip: Option<(Rect, &'static str)>,
    tray: Tray,
    show_msg: u32,
    taskbar_msg: u32,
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

fn set_clipboard(hwnd: HWND, text: &str) -> Result<()> {
    let text: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(Some(hwnd))?;
        let result = (|| {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&text[..]))?;
            let target = GlobalLock(memory) as *mut u16;
            if target.is_null() {
                return Err(Error::from_thread());
            }
            target.copy_from_nonoverlapping(text.as_ptr(), text.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0)))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

fn set_opacity(hwnd: HWND, percent: u8) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let layered = WS_EX_LAYERED.0 as isize;
        // A solid window stays unlayered, which is cheaper to compose
        let wanted = if percent < 100 { style | layered } else { style & !layered };
        if wanted != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
        }
        if percent < 100 {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (percent.max(60) as u32 * 255 / 100) as u8, LWA_ALPHA);
        }
    }
}

fn point(lp: LPARAM) -> (i32, i32) {
    (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32)
}

pub fn report(hwnd: Option<HWND>, text: &str) {
    unsafe {
        MessageBoxW(hwnd, &HSTRING::from(text), w!("StickyTodo"), MB_OK | MB_ICONERROR);
    }
}

fn show_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("StickyTodo.Show")) }
}

/// Returns None when another instance runs; unless this is the login start, that one is asked to show itself.
pub fn claim_instance(startup: bool) -> Option<HANDLE> {
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\StickyTodo"));
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(mutex.unwrap_or_default());
        }
        // The other instance may still be creating its window
        for _ in 0..if startup { 0 } else { 30 } {
            if let Ok(hwnd) = FindWindowW(CLASS, None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(hwnd), show_message(), WPARAM(0), LPARAM(0));
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }
}

fn create_tips(hwnd: HWND) -> Result<HWND> {
    let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
    unsafe { CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, None, style, 0, 0, 0, 0, Some(hwnd), None, None, None) }
}

pub fn run(path: PathBuf, startup: bool) -> Result<()> {
    let data = match Data::load(&path) {
        Ok(data) => data,
        Err(e) => {
            report(None, &format!("Không đọc được danh sách việc.\n{}\n{e}", path.display()));
            return Ok(());
        }
    };
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        });
        let (x, y) = data.settings.pos.unwrap_or_default();
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("StickyTodo"), WS_POPUP | WS_CLIPCHILDREN,
            x, y, 320, 420, None, None, Some(instance.into()), None)?;
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, size_of_val(&round) as u32);

        let today = Date::today();
        let view = View { today, selected: today, month: (today.y, today.m), calendar: false, form: false, tall_form: false, scroll: 0.0, hold: None,
            expanded: vec![], note: None, import: None, settings: None };
        let renderer = Renderer::new(hwnd)?;
        let layout = layout::build(&data, &view, (320.0, 420.0), &|_, _, _| 0.0);
        let mut app = App { hwnd, path, data, view, layout, renderer, form: None, form_error: "",
            mouse: None, pressed: None, focus: None, ticked: None, copied: None, wants_menu: None, wants_file: false, wants_color: None, tips: create_tips(hwnd)?, tip: None, tray: Tray::new(hwnd, instance.into())?,
            show_msg: show_message(), taskbar_msg: RegisterWindowMessageW(w!("TaskbarCreated")), fitted: 0, message: None };
        if app.data.settings.pos.is_none() {
            let (left, top, width, _) = work_area(hwnd);
            let s = scale(hwnd);
            app.data.settings.pos = Some((left + width - ((app.data.settings.size.0 + 20.0) * s) as i32, top + (20.0 * s) as i32));
        }
        app.pin();
        app.refresh();
        app.tray.add();
        let _ = autostart::set(app.data.settings.autostart);
        let show = !startup || app.data.has_open(today);
        APP.set(Some(app));
        SetTimer(Some(hwnd), DAY_TIMER, ms_to_midnight(), None);
        if show {
            let _ = ShowWindow(hwnd, if startup { SW_SHOWNOACTIVATE } else { SW_SHOW });
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN && APP.with_borrow_mut(|a| a.as_mut().is_some_and(|a| a.key(msg.hwnd, VIRTUAL_KEY(msg.wParam.0 as u16)))) {
                after_event(hwnd);
                continue;
            }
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
        layout::build(&self.data, &self.view, size, &|t, style, w| self.renderer.measure(t, style, w))
    }

    fn relayout(&mut self) {
        self.layout = self.build(self.client_size());
        self.view.scroll = self.layout.scroll;
        self.tray.set_tip(format!("StickyTodo: {}", self.data.count_label(self.view.today)));
        if let Some(form) = &mut self.form {
            form.place(&self.layout.fields, scale(self.hwnd));
        }
        self.update_tip();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn tip_text(&self, rect: Rect, hit: Hit) -> Option<&'static str> {
        Some(match hit {
            Hit::Add => "Thêm việc",
            Hit::Import => "Nhập từ file .md",
            Hit::Calendar if self.view.calendar => "Đóng lịch",
            Hit::Calendar => "Mở lịch",
            Hit::Pin if self.data.settings.pinned => "Bỏ ghim",
            Hit::Pin => "Ghim trên cùng",
            Hit::Menu => "Menu",
            Hit::PrevMonth => "Tháng trước",
            Hit::NextMonth => "Tháng sau",
            // The wide one is the task's own text
            Hit::Edit(_) if rect.w <= 28.0 => "Sửa",
            Hit::Delete(_) => "Xoá",
            Hit::Copy(..) => "Chép lệnh",
            _ => return None,
        })
    }

    /// Points the tooltip at the button under the mouse.
    fn update_tip(&mut self) {
        let under = self.mouse.and_then(|(x, y)| self.layout.hits.iter().find(|(r, _)| r.contains(x, y)));
        let tip = under.and_then(|(rect, hit)| Some((*rect, self.tip_text(*rect, *hit)?)));
        if tip == self.tip {
            return;
        }
        self.tip = tip;
        let mut info = TTTOOLINFOW { cbSize: size_of::<TTTOOLINFOW>() as u32, hwnd: self.hwnd, uId: 1, ..Default::default() };
        unsafe {
            SendMessageW(self.tips, TTM_DELTOOLW, None, Some(LPARAM(&info as *const _ as isize)));
            if let Some((r, text)) = tip {
                let s = scale(self.hwnd);
                let text = HSTRING::from(text);
                info.lpszText = PWSTR(text.as_ptr() as *mut _);
                info.rect = RECT { left: (r.x * s) as i32, top: (r.y * s) as i32, right: ((r.x + r.w) * s) as i32, bottom: ((r.y + r.h) * s) as i32 };
                SendMessageW(self.tips, TTM_ADDTOOLW, None, Some(LPARAM(&info as *const _ as isize)));
            }
        }
    }

    /// Sizes the window for what is open, growing past the user's own size only while needed.
    fn refresh(&mut self) {
        let settings = &self.data.settings;
        FOLDED.set(settings.folded);
        COLORS.set(settings.look.colors);
        if let Err(e) = self.renderer.set_look(&settings.look) {
            self.message = Some(format!("Không đổi được kiểu chữ.\n{e}"));
        }
        set_opacity(self.hwnd, settings.look.opacity);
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
        // A look that is only being previewed does not go to disk
        let look = self.data.settings.look;
        self.data.settings.look = self.view.settings.unwrap_or(look);
        let result = self.data.save(&self.path);
        self.data.settings.look = look;
        if let Err(e) = result {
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
            focus: self.focus,
            strike: self.ticked.map(|(id, at)| (id, (at.elapsed().as_secs_f32() / STRIKE.as_secs_f32()).min(1.0))),
            form_error: self.form_error,
            copied: self.copied,
        };
        if self.renderer.draw(&frame).is_err() {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    fn to_dip(&self, lp: LPARAM) -> (f32, f32) {
        let ((x, y), s) = (point(lp), scale(self.hwnd));
        (x as f32 / s, y as f32 / s)
    }

    fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn open_form(&mut self, id: Option<u64>) {
        self.close_form();
        let task = self.data.tasks.iter().find(|t| Some(t.id) == id);
        match Form::open(self.hwnd, task, self.view.selected) {
            Ok(form) => {
                self.form = Some(form);
                self.view.form = true;
                self.fit_form();
            }
            Err(e) => self.message = Some(format!("Không mở được ô nhập việc.\n{e}")),
        }
    }

    fn open_settings(&mut self) {
        self.close_form();
        self.view.settings = Some(self.data.settings.look);
        self.view.form = true;
        self.view.calendar = false;
        self.view.scroll = 0.0;
        self.data.settings.folded = false;
    }

    fn drag_opacity(&mut self, x: f32) {
        let Some((r, _)) = self.layout.panel.iter().find(|(_, h)| *h == Hit::Opacity) else { return };
        let part = ((x - r.x - 8.0) / (r.w - 16.0)).clamp(0.0, 1.0);
        self.set_opacity(60 + (part * 8.0).round() as u8 * 5);
    }

    fn set_opacity(&mut self, percent: u8) {
        self.data.settings.look.opacity = percent.clamp(60, 100);
        self.refresh();
    }

    fn open_import(&mut self, path: &Path) {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let text = match std::fs::read(path).map(String::from_utf8) {
            Ok(Ok(text)) => text,
            Ok(Err(_)) => return self.message = Some(format!("Không đọc được {file}: file không ở dạng UTF-8.")),
            Err(e) => return self.message = Some(format!("Không đọc được {file}.\n{e}")),
        };
        let import = Import::new(&file, &text, &self.data);
        if import.picks.is_empty() {
            return self.message = Some("File này không có dòng \"- [ ]\" nào để nhập.".into());
        }
        self.close_form();
        match Form::open_date(self.hwnd, self.view.selected) {
            Ok(form) => {
                self.form = Some(form);
                self.view.form = true;
                self.view.import = Some(import);
                self.view.calendar = false;
                self.view.scroll = 0.0;
                self.refresh();
            }
            Err(e) => self.message = Some(format!("Không mở được ô chọn ngày.\n{e}")),
        }
    }

    /// Gives the detail box room for long text; returns whether its size changed.
    fn fit_form(&mut self) -> bool {
        let tall = self.form.as_ref().is_some_and(|f| f.is_long());
        std::mem::replace(&mut self.view.tall_form, tall) != tall
    }

    fn close_form(&mut self) {
        if self.form.take().is_some() {
            unsafe {
                let _ = SetFocus(Some(self.hwnd));
            }
        }
        self.view.form = false;
        self.view.import = None;
        if let Some(look) = self.view.settings.take() {
            self.data.settings.look = look;
        }
        self.view.tall_form = false;
        self.form_error = "";
    }

    fn select(&mut self, day: Date) {
        self.close_form();
        self.view.selected = day;
        self.view.scroll = 0.0;
        self.end_hold();
    }

    fn go_today(&mut self) {
        let today = self.view.today;
        self.view.month = (today.y, today.m);
        self.select(today);
    }

    /// Moves to the new day after midnight, a resume or a clock change.
    fn check_day(&mut self) {
        unsafe {
            SetTimer(Some(self.hwnd), DAY_TIMER, ms_to_midnight(), None);
        }
        let (old, new) = (self.view.today, Date::today());
        if old == new {
            return;
        }
        self.view.today = new;
        let visible = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        if self.view.form || (visible && self.view.selected != old) {
            return self.relayout();
        }
        self.view.month = (new.y, new.m);
        self.select(if visible { rollover(self.view.selected, old, new) } else { new });
        self.refresh();
        let show = if self.data.has_open(new) { SW_SHOWNOACTIVATE } else { SW_HIDE };
        unsafe {
            let _ = ShowWindow(self.hwnd, show);
        }
    }

    /// Brings the note up: as it was when merely covered, at today when hidden.
    fn summon(&mut self, reset: bool) {
        self.check_day();
        let hidden = !unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        if (reset || hidden) && !self.view.form {
            self.view.calendar = false;
            self.go_today();
        }
        self.refresh();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            if !self.data.settings.pinned {
                // Raises the note even when Windows refuses to hand over the foreground
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                self.pin();
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    fn end_hold(&mut self) {
        self.view.hold = None;
        self.ticked = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TICK_TIMER);
        }
    }

    fn is_done(&self, id: u64) -> bool {
        self.data.tasks.iter().any(|t| t.id == id && t.done)
    }

    fn toggle_step(&mut self, id: u64, line: usize) {
        let was = self.is_done(id);
        self.data.toggle_step(id, line);
        self.save();
        if self.is_done(id) != was {
            self.hold(id);
        }
    }

    fn copy(&mut self, hit: Hit, id: u64, line: Option<usize>, block: usize) {
        let Some(task) = self.data.tasks.iter().find(|t| t.id == id) else { return };
        let (intro, steps) = steps::parse(&task.detail);
        let note = match line {
            None => intro,
            Some(line) => steps.into_iter().find(|s| s.line == line).map_or(vec![], |s| s.note),
        };
        let Some(Block::Code(text)) = note.get(block) else { return };
        match set_clipboard(self.hwnd, text) {
            Ok(()) => {
                self.copied = Some(hit);
                unsafe {
                    SetTimer(Some(self.hwnd), COPY_TIMER, 1500, None);
                }
            }
            Err(e) => self.message = Some(format!("Không chép được lệnh.\n{e}")),
        }
    }

    fn toggle(&mut self, id: u64) {
        self.data.toggle(id);
        self.save();
        self.hold(id);
    }

    /// Plays the strike and keeps the task in place until it ends.
    fn hold(&mut self, id: u64) {
        self.end_hold();
        let mut animate = BOOL(1);
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut animate as *mut _ as *mut _), Default::default());
            if animate.as_bool() {
                self.view.hold = Some(id);
                self.ticked = Some((id, Instant::now()));
                SetTimer(Some(self.hwnd), TICK_TIMER, 16, None);
            }
        }
    }

    fn submit(&mut self) {
        if self.view.settings.take().is_some() {
            self.save();
            return self.close_form();
        }
        let Some(form) = &self.form else { return };
        if let Some(import) = &self.view.import {
            if import.chosen() == 0 {
                self.form_error = "Chọn ít nhất một phần";
                return;
            }
            let day = form.date();
            for pick in import.picks.iter().filter(|p| p.on) {
                self.data.import(&pick.title, &pick.detail, day);
            }
            self.save();
            self.view.month = (day.y, day.m);
            return self.select(day);
        }
        let (title, detail, date) = form.values();
        if self.data.upsert(form.id, &title, &detail, date) {
            self.save();
            self.close_form();
        } else {
            self.form_error = "Nhập tiêu đề trước đã";
            unsafe {
                let _ = SetFocus(Some(form.fields[0]));
            }
        }
    }

    fn act(&mut self, hit: Hit) {
        match hit {
            Hit::Calendar => {
                self.view.calendar = !self.view.calendar || self.data.settings.folded;
                self.data.settings.folded = false;
                self.go_today();
            }
            Hit::Pin => {
                self.data.settings.pinned = !self.data.settings.pinned;
                self.pin();
                self.save();
            }
            Hit::Menu => {
                let (rc, s) = (window_rect(self.hwnd), scale(self.hwnd));
                let at = self.layout.hits.iter().find(|(_, h)| *h == Hit::Menu).map(|(r, _)| (r.x + r.w, r.y + r.h));
                self.wants_menu = at.map(|(x, y)| (rc.left + (x * s) as i32, rc.top + (y * s) as i32));
            }
            Hit::PrevMonth => self.view.month = add_months(self.view.month.0, self.view.month.1, -1),
            Hit::NextMonth => self.view.month = add_months(self.view.month.0, self.view.month.1, 1),
            Hit::Today => self.go_today(),
            Hit::Day(day) => self.select(day),
            Hit::Check(id) => self.toggle(id),
            Hit::Edit(id) => self.open_form(Some(id)),
            Hit::Expand(id) => {
                let open = &mut self.view.expanded;
                match open.iter().position(|e| *e == id) {
                    Some(i) => drop(open.remove(i)),
                    None => open.push(id),
                }
            }
            Hit::Step(id, line) => self.toggle_step(id, line),
            Hit::Note(id, line) => self.view.note = if self.view.note == Some((id, line)) { None } else { Some((id, line)) },
            Hit::Copy(id, line, block) => self.copy(hit, id, line, block),
            Hit::Delete(id) => {
                if self.form.as_ref().is_some_and(|f| f.id == Some(id)) {
                    self.close_form();
                }
                self.data.tasks.retain(|t| t.id != id);
                self.save();
            }
            Hit::Add => self.open_form(None),
            Hit::Import => self.wants_file = true,
            Hit::Pick(i) => {
                if let Some(pick) = self.view.import.as_mut().and_then(|import| import.picks.get_mut(i)) {
                    pick.on = !pick.on;
                }
                self.form_error = "";
            }
            Hit::Theme(i) => self.data.settings.look.colors = THEMES[i].1,
            Hit::Color(i) => self.wants_color = Some(i),
            Hit::Size(size) => self.data.settings.look.size = size,
            Hit::Hand(hand) => self.data.settings.look.hand = hand,
            Hit::Opacity => {}
            Hit::Cancel => self.close_form(),
            Hit::Save => self.submit(),
            Hit::Field(_) => {}
        }
        self.refresh();
        if self.focus.is_some_and(|f| !self.layout.order.iter().any(|(_, h)| *h == f)) {
            self.focus = None;
        }
    }

    fn command(&mut self, id: i32) {
        let is = |c: Command| id == c as i32;
        if is(Command::Settings) {
            self.open_settings();
        } else if is(Command::Fold) {
            self.close_form();
            self.view.calendar = false;
            self.go_today();
            self.data.settings.folded = !self.data.settings.folded;
        } else if is(Command::Autostart) {
            let on = !self.data.settings.autostart;
            match autostart::set(on) {
                Ok(()) => self.data.settings.autostart = on,
                Err(e) => self.message = Some(format!("Không đổi được mục Chạy cùng Windows.\n{e}")),
            }
        } else if is(Command::ClearDone) {
            self.end_hold();
            self.data.clear_done(self.view.selected);
            if self.form.as_ref().is_some_and(|f| f.id.is_some_and(|id| !self.data.tasks.iter().any(|t| t.id == id))) {
                self.close_form();
            }
        } else {
            return self.summon(false);
        }
        self.save();
        self.refresh();
        if let Some(form) = &self.form {
            for &hwnd in &form.fields {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
            }
        }
    }

    fn move_focus(&mut self, back: bool) {
        let focused = unsafe { GetFocus() };
        let field = self.form.as_ref().and_then(|f| f.fields.iter().position(|h| *h == focused || unsafe { GetParent(focused) }.is_ok_and(|p| p == *h)));
        let current = field.map(Hit::Field).or(self.focus);
        let order = &self.layout.order;
        let next = match current.and_then(|c| order.iter().position(|(_, h)| *h == c)) {
            Some(i) => (i + if back { order.len() - 1 } else { 1 }) % order.len(),
            None if back => order.len() - 1,
            None => 0,
        };
        let (at, hit) = order[next];
        self.focus = Some(hit);
        let target = match (hit, &self.form) {
            (Hit::Field(i), Some(form)) => form.fields[i],
            _ => self.hwnd,
        };
        unsafe {
            let _ = SetFocus(Some(target));
        }
        let in_list = matches!(hit, Hit::Check(_) | Hit::Edit(_) | Hit::Delete(_) | Hit::Expand(_) | Hit::Step(..) | Hit::Note(..) | Hit::Copy(..) | Hit::Pick(_)
            | Hit::Theme(_) | Hit::Color(_) | Hit::Size(_) | Hit::Hand(_) | Hit::Opacity);
        if in_list {
            let list = self.layout.list;
            let below = (at.y + at.h - list.y - list.h).max(0.0);
            let above = (list.y - at.y).max(0.0);
            self.view.scroll += if above > 0.0 { -above } else { below };
        }
        self.relayout();
    }

    /// Returns true when the key was used.
    fn key(&mut self, target: HWND, key: VIRTUAL_KEY) -> bool {
        let field = self.form.as_ref().and_then(|f| f.fields.iter().position(|h| *h == target));
        if field.is_none() && target != self.hwnd {
            return false;
        }
        match key {
            VK_TAB => self.move_focus(unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0),
            VK_LEFT | VK_RIGHT if self.focus == Some(Hit::Opacity) => {
                let now = self.data.settings.look.opacity;
                self.set_opacity(if key == VK_LEFT { now.saturating_sub(5) } else { now.saturating_add(5) });
            }
            VK_ESCAPE if self.view.form => self.act(Hit::Cancel),
            VK_ESCAPE if self.view.calendar => self.act(Hit::Calendar),
            VK_RETURN if field == Some(0) => self.act(Hit::Save),
            VK_RETURN | VK_SPACE if field.is_none() => match self.focus {
                Some(hit) => self.act(hit),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    fn mouse_moved(&mut self, at: Option<(f32, f32)>) {
        let under = |p: Option<(f32, f32)>| p.map(|(x, y)| (self.layout.hit(x, y), self.layout.row_at(x, y)));
        let changed = under(self.mouse) != under(at);
        if at.is_some() && self.mouse.is_none() {
            unsafe {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                });
            }
        }
        self.mouse = at;
        self.update_tip();
        if changed {
            self.redraw();
        }
    }

    fn animate(&mut self) {
        let Some((_, at)) = self.ticked else { return self.end_hold() };
        if at.elapsed() >= HOLD {
            self.end_hold();
            self.relayout();
        } else {
            if at.elapsed() >= STRIKE {
                unsafe {
                    SetTimer(Some(self.hwnd), TICK_TIMER, (HOLD - STRIKE).as_millis() as u32, None);
                }
            }
            self.redraw();
        }
    }

    /// Returns None for messages that need default handling.
    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let handled = self.dispatch(msg, wp, lp);
        if matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP) {
            let event = MSG { hwnd: self.hwnd, message: msg, wParam: wp, lParam: lp, ..Default::default() };
            unsafe { SendMessageW(self.tips, TTM_RELAYEVENT, None, Some(LPARAM(&event as *const _ as isize))) };
        }
        handled
    }

    fn dispatch(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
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
            WM_MOUSEMOVE => {
                let at = self.to_dip(lp);
                if self.pressed == Some(Hit::Opacity) && wp.0 & 1 != 0 {
                    self.drag_opacity(at.0);
                }
                self.mouse_moved(Some(at));
            }
            WM_MOUSELEAVE => self.mouse_moved(None),
            WM_LBUTTONDOWN => {
                let (x, y) = self.to_dip(lp);
                self.pressed = self.layout.hit(x, y);
                self.focus = None;
                if self.pressed == Some(Hit::Opacity) {
                    unsafe { SetCapture(self.hwnd) };
                    self.drag_opacity(x);
                }
                self.redraw();
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let (x, y) = self.to_dip(lp);
                if let Some(hit) = self.pressed.take().filter(|p| self.layout.hit(x, y) == Some(*p)) {
                    self.act(hit);
                }
            }
            WM_MOUSEWHEEL => {
                self.view.scroll -= (wp.0 >> 16) as i16 as f32 / 120.0 * 48.0;
                self.relayout();
            }
            WM_TIMER if wp.0 == TICK_TIMER => self.animate(),
            WM_TIMER if wp.0 == COPY_TIMER => {
                self.copied = None;
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), COPY_TIMER);
                }
                self.redraw();
            }
            WM_TIMER if wp.0 == DAY_TIMER => self.check_day(),
            WM_TIMECHANGE => self.check_day(),
            WM_POWERBROADCAST => {
                if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                    self.check_day();
                }
                return Some(LRESULT(1));
            }
            WM_DISPLAYCHANGE => self.refresh(),
            m if m == self.show_msg => self.summon(true),
            m if m == self.taskbar_msg => self.tray.add(),
            tray::MESSAGE => match lp.0 as u32 & 0xFFFF {
                NIN_SELECT | tray::KEY_SELECT => self.summon(false),
                WM_CONTEXTMENU => self.wants_menu = Some(point(LPARAM(wp.0 as isize))),
                _ => {}
            },
            WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
                if self.fit_form() {
                    self.refresh();
                } else if !self.form_error.is_empty() {
                    self.redraw();
                }
                self.form_error = "";
            }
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
        WM_CTLCOLOREDIT => {
            let p = palette(COLORS.get());
            let mut brush = EDIT_BRUSH.get();
            let result = edit_colors(HDC(wp.0 as *mut _), p.paper, p.text, &mut brush);
            EDIT_BRUSH.set(brush);
            return result;
        }
        WM_DESTROY => unsafe {
            drop(APP.take());
            PostQuitMessage(0);
            return LRESULT(0);
        },
        _ => {}
    }
    let handled = APP.with(|app| match app.try_borrow_mut().as_deref_mut() {
        Ok(Some(app)) => app.handle(msg, wp, lp),
        _ => None,
    });
    if handled.is_some() {
        after_event(hwnd);
    }
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wp, lp) })
}

/// Runs what opens a modal loop, which must not happen while APP is borrowed.
fn after_event(hwnd: HWND) {
    let (message, menu, file, color) = APP.with(|app| match app.try_borrow_mut().as_deref_mut() {
        Ok(Some(app)) => {
            let menu = app.wants_menu.take().map(|at| (app.data.settings.clone(), at));
            (app.message.take(), menu, std::mem::take(&mut app.wants_file), app.wants_color.take())
        }
        _ => (None, None, false, None),
    });
    if let Some(text) = message {
        report(Some(hwnd), &text);
    }
    if file && let Some(path) = pick_file(hwnd) {
        APP.with_borrow_mut(|app| {
            if let Some(app) = app {
                app.open_import(&path);
            }
        });
        after_event(hwnd);
    }
    if let Some(i) = color {
        let now = COLORS.get();
        if let Some(picked) = pick_color(hwnd, [now.paper, now.text, now.accent][i]) {
            APP.with_borrow_mut(|app| {
                // The panel may have been closed from the tray menu meanwhile
                if let Some(app) = app.as_mut().filter(|a| a.view.settings.is_some()) {
                    let c = &mut app.data.settings.look.colors;
                    *[&mut c.paper, &mut c.text, &mut c.accent][i] = picked;
                    app.refresh();
                }
            });
        }
    }
    let Some((settings, at)) = menu else { return };
    match show_menu(hwnd, &settings, at) {
        0 => {}
        id if id == Command::Hide as i32 => unsafe {
            APP.with_borrow_mut(|app| {
                if let Some(app) = app {
                    app.view.calendar = false;
                    app.go_today();
                    app.refresh();
                }
            });
            let _ = ShowWindow(hwnd, SW_HIDE);
        },
        id if id == Command::Quit as i32 => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        id => {
            APP.with_borrow_mut(|app| {
                if let Some(app) = app {
                    app.command(id);
                }
            });
            after_event(hwnd);
        }
    }
}

fn pick_color(hwnd: HWND, now: u32) -> Option<u32> {
    let swap = |c: u32| (c & 0xFF) << 16 | c & 0xFF00 | c >> 16;
    let mut custom = [COLORREF(0xFFFFFF); 16];
    let mut options = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: hwnd,
        rgbResult: COLORREF(swap(now)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    unsafe { ChooseColorW(&mut options) }.as_bool().then(|| swap(options.rgbResult.0))
}

fn pick_file(hwnd: HWND) -> Option<PathBuf> {
    let mut path = vec![0u16; 32768];
    let mut options = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: w!("Markdown (*.md)\0*.md;*.markdown;*.txt\0"),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    let picked = unsafe { GetOpenFileNameW(&mut options) }.as_bool();
    let len = path.iter().position(|c| *c == 0)?;
    picked.then(|| PathBuf::from(OsString::from_wide(&path[..len])))
}

/// Returns the chosen command, or 0.
fn show_menu(hwnd: HWND, settings: &Settings, (x, y): (i32, i32)) -> i32 {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        let add = |menu: HMENU, id: Command, text: PCWSTR, checked: bool| {
            let _ = AppendMenuW(menu, if checked { MF_STRING | MF_CHECKED } else { MF_STRING }, id as usize, text);
        };
        add(menu, Command::Settings, w!("Cài đặt"), false);
        add(menu, Command::Fold, if settings.folded { w!("Mở rộng") } else { w!("Thu gọn") }, false);
        add(menu, Command::Autostart, w!("Chạy cùng Windows"), settings.autostart);
        add(menu, Command::ClearDone, w!("Xoá việc đã xong"), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let visible = IsWindowVisible(hwnd).as_bool();
        add(menu, if visible { Command::Hide } else { Command::Show }, if visible { w!("Ẩn") } else { w!("Hiện") }, false);
        add(menu, Command::Quit, w!("Thoát"), false);
        // Without this a menu opened from the tray would not close on a click elsewhere
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTALIGN, x, y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        chosen.0
    }
}
