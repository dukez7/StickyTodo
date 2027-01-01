use crate::date::Date;
use crate::layout::Rect;
use crate::store::Task;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

pub struct Form {
    pub id: Option<u64>,
    /// Title, detail, date; the date alone for an import
    pub fields: Vec<HWND>,
    font: HFONT,
    font_scale: f32,
}

fn text(hwnd: HWND) -> String {
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(hwnd) as usize + 1];
        let len = GetWindowTextW(hwnd, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..len])
    }
}

unsafe fn child(parent: HWND, class: PCWSTR, value: &str, style: i32) -> Result<HWND> {
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32);
    unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), class, &HSTRING::from(value), style, 0, 0, 10, 10, Some(parent), None, None, None) }
}

impl Form {
    pub fn open_date(parent: HWND, day: Date) -> Result<Form> {
        unsafe {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_DATE_CLASSES | ICC_STANDARD_CLASSES,
            });
            let picker = child(parent, DATETIMEPICK_CLASSW, "", DTS_SHORTDATEFORMAT as i32)?;
            SendMessageW(picker, DTM_SETFORMATW, None, Some(LPARAM(w!("dd/MM/yyyy").as_ptr() as isize)));
            let time = SYSTEMTIME { wYear: day.y as u16, wMonth: day.m as u16, wDay: day.d as u16, ..Default::default() };
            SendMessageW(picker, DTM_SETSYSTEMTIME, Some(WPARAM(GDT_VALID.0 as usize)), Some(LPARAM(&time as *const _ as isize)));
            Ok(Form { id: None, fields: vec![picker], font: HFONT::default(), font_scale: 0.0 })
        }
    }

    pub fn open(parent: HWND, task: Option<&Task>, date: Date) -> Result<Form> {
        unsafe {
            let mut form = Form::open_date(parent, task.map_or(date, |t| t.date))?;
            let title = child(parent, w!("EDIT"), task.map_or("", |t| &t.title), ES_AUTOHSCROLL)?;
            let detail = task.map_or(String::new(), |t| t.detail.replace('\n', "\r\n"));
            let detail = child(parent, w!("EDIT"), &detail, ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL)?;
            SendMessageW(title, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(w!("Tiêu đề").as_ptr() as isize)));
            SendMessageW(detail, EM_SETLIMITTEXT, Some(WPARAM(0)), None);
            // Text copied from editors often ends its lines with a bare LF
            SendMessageW(detail, EM_SETEXTENDEDSTYLE, Some(WPARAM(ES_EX_ALLOWEOL_LF as usize)), Some(LPARAM(ES_EX_ALLOWEOL_LF as isize)));
            let _ = SetWindowSubclass(detail, Some(detail_proc), 1, 0);
            let _ = SetFocus(Some(title));
            form.id = task.map(|t| t.id);
            form.fields.splice(0..0, [title, detail]);
            Ok(form)
        }
    }

    pub fn is_long(&self) -> bool {
        self.fields.len() > 1 && unsafe { SendMessageW(self.fields[1], EM_GETLINECOUNT, None, None).0 > 2 }
    }

    pub fn date(&self) -> Date {
        let mut t = SYSTEMTIME::default();
        unsafe { SendMessageW(self.fields[self.fields.len() - 1], DTM_GETSYSTEMTIME, None, Some(LPARAM(&mut t as *mut _ as isize))) };
        Date { y: t.wYear.into(), m: t.wMonth.into(), d: t.wDay.into() }
    }

    pub fn values(&self) -> (String, String, Date) {
        (text(self.fields[0]), text(self.fields[1]), self.date())
    }

    pub fn place(&mut self, boxes: &[Rect], scale: f32) {
        unsafe {
            if self.font_scale != scale {
                let font = CreateFontW((-14.0 * scale) as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
                for &hwnd in &self.fields {
                    SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
                }
                let _ = DeleteObject(self.font.into());
                (self.font, self.font_scale) = (font, scale);
            }
            for (i, hwnd) in self.fields.iter().copied().enumerate() {
                let (dx, dy) = if i + 1 == self.fields.len() { (1.0, 1.0) } else { (8.0, 4.0) };
                let b = boxes[i];
                let px = |v: f32| (v * scale).round() as i32;
                let _ = MoveWindow(hwnd, px(b.x + dx), px(b.y + dy), px(b.w - 2.0 * dx), px(b.h - 2.0 * dy), true);
            }
        }
    }
}

// EM_SETCUEBANNER does nothing on multi-line edits
extern "system" fn detail_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    unsafe {
        if msg == WM_MOUSEWHEEL {
            // Edits without a scroll bar ignore the wheel
            let lines = -((wp.0 >> 16) as i16 as isize) * 3 / 120;
            return SendMessageW(hwnd, EM_LINESCROLL, None, Some(LPARAM(lines)));
        }
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if msg == WM_PAINT && GetWindowTextLengthW(hwnd) == 0 {
            let dc = GetDC(Some(hwnd));
            let font = SendMessageW(hwnd, WM_GETFONT, None, None);
            let old = SelectObject(dc, HGDIOBJ(font.0 as *mut _));
            SetTextColor(dc, COLORREF(GetSysColor(COLOR_GRAYTEXT)));
            SetBkMode(dc, TRANSPARENT);
            let mut cue: Vec<u16> = "Chi tiết (không bắt buộc)".encode_utf16().collect();
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            DrawTextW(dc, &mut cue, &mut rc, DT_LEFT | DT_NOPREFIX);
            SelectObject(dc, old);
            ReleaseDC(Some(hwnd), dc);
        } else if msg == WM_CHAR {
            // Edits repaint only the changed characters, which would leave parts of the cue behind
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
        result
    }
}

impl Drop for Form {
    fn drop(&mut self) {
        unsafe {
            for &hwnd in &self.fields {
                let _ = DestroyWindow(hwnd);
            }
            let _ = DeleteObject(self.font.into());
        }
    }
}

/// Colors an EDIT to match the paper. The brush is cached until the color changes.
pub fn edit_colors(dc: HDC, paper: u32, text: u32, brush: &mut (u32, HBRUSH)) -> LRESULT {
    let bgr = |c: u32| COLORREF((c & 0xFF) << 16 | c & 0xFF00 | c >> 16);
    unsafe {
        if brush.0 != paper || brush.1.is_invalid() {
            let _ = DeleteObject(brush.1.into());
            *brush = (paper, CreateSolidBrush(bgr(paper)));
        }
        SetTextColor(dc, bgr(text));
        SetBkColor(dc, bgr(paper));
    }
    LRESULT(brush.1.0 as isize)
}
