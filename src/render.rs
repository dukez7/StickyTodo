use crate::date::Date;
use crate::layout::{Hit, Layout, Rect, View};
use crate::store::{Data, Paper};
use std::ffi::c_void;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

static HAND_FONT: &[u8] = include_bytes!("../assets/PatrickHand-Regular.ttf");

/// 0xRRGGBB
#[derive(Clone, Copy)]
pub struct Palette {
    pub paper: u32,
    pub text: u32,
    pub muted: u32,
    pub line: u32,
}

pub fn palette(paper: Paper) -> Palette {
    let (paper, text, muted, line) = match paper {
        Paper::Yellow => (0xFFF3B8, 0x3A2F0B, 0x7A6A30, 0xE6D480),
        Paper::Light => (0xFFFFFF, 0x1F1F1F, 0x7A6A30, 0xDDDDDD),
        Paper::Dark => (0x2A2A2A, 0xF2F2F2, 0xA8A08A, 0x484848),
    };
    Palette { paper, text, muted, line }
}

pub struct Frame<'a> {
    pub data: &'a Data,
    pub view: &'a View,
    pub layout: &'a Layout,
    pub mouse: Option<(f32, f32)>,
    pub focus: Option<Hit>,
    /// Task id and progress 0..=1 of the running strike animation
    pub strike: Option<(u64, f32)>,
    pub form_error: &'a str,
}

struct Formats {
    title: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    done_title: IDWriteTextFormat,
    done_detail: IDWriteTextFormat,
    /// 13 px, centered both ways
    button: IDWriteTextFormat,
    weekday: IDWriteTextFormat,
    icon: IDWriteTextFormat,
}

pub struct Renderer {
    hwnd: HWND,
    factory: ID2D1Factory,
    write: IDWriteFactory5,
    formats: Formats,
    strike: ID2D1PathGeometry,
    tick: ID2D1PathGeometry,
    round: ID2D1StrokeStyle,
    target: Option<ID2D1HwndRenderTarget>,
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

fn d2d(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }
}

fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: d2d(r), radiusX: radius, radiusY: radius }
}

fn inset(r: Rect, by: f32) -> Rect {
    Rect::new(r.x + by, r.y + by, r.w - 2.0 * by, r.h - 2.0 * by)
}

fn formats(write: &IDWriteFactory5) -> Result<Formats> {
    unsafe {
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let file = loader.CreateInMemoryFontFileReference(write, HAND_FONT.as_ptr() as *const c_void, HAND_FONT.len() as u32, None)?;
        let builder = write.CreateFontSetBuilder()?;
        builder.AddFontFile(&file)?;
        let hand = write.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
        let hand: IDWriteFontCollection = hand.cast()?;

        let make = |family: PCWSTR, fonts: Option<&IDWriteFontCollection>, weight: i32, size: f32, line: f32| -> Result<IDWriteTextFormat> {
            let f = write.CreateTextFormat(family, fonts, DWRITE_FONT_WEIGHT(weight as _), DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL, size, w!("vi-VN"))?;
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.76)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            Ok(f)
        };
        let centered = |f: IDWriteTextFormat| -> Result<IDWriteTextFormat> {
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(f)
        };
        let ui = w!("Segoe UI");
        let icon = centered(make(w!("Segoe Fluent Icons"), None, 400, 14.0, 16.0)?)?;
        icon.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_DEFAULT, 0.0, 0.0)?;
        Ok(Formats {
            title: make(ui, None, 500, 15.0, 22.0)?,
            detail: make(ui, None, 400, 13.0, 18.0)?,
            done_title: make(w!("Patrick Hand"), Some(&hand), 400, 17.0, 22.0)?,
            done_detail: make(w!("Patrick Hand"), Some(&hand), 400, 15.0, 18.0)?,
            button: centered(make(ui, None, 400, 13.0, 18.0)?)?,
            weekday: centered(make(ui, None, 400, 12.0, 16.0)?)?,
            icon,
        })
    }
}

fn curve(factory: &ID2D1Factory, start: (f32, f32), beziers: &[[f32; 6]]) -> Result<ID2D1PathGeometry> {
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(v(start.0, start.1), D2D1_FIGURE_BEGIN_HOLLOW);
        for b in beziers {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(b[0], b[1]), point2: v(b[2], b[3]), point3: v(b[4], b[5]) });
        }
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(path)
    }
}

impl Renderer {
    pub fn new(hwnd: HWND) -> Result<Renderer> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Renderer {
                hwnd,
                formats: formats(&write)?,
                strike: curve(&factory, (1.0, 12.0), &[
                    [30.0, 7.0, 52.0, 14.0, 84.0, 10.0],
                    [116.0, 6.0, 140.0, 8.0, 160.0, 11.0],
                    [180.0, 14.0, 188.0, 9.0, 199.0, 7.0],
                ])?,
                tick: curve(&factory, (4.0, 9.5), &[[5.5, 11.0, 6.5, 12.5, 7.5, 14.0], [9.0, 9.5, 11.5, 6.0, 15.0, 3.0]])?,
                round: factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, ..Default::default() },
                    None,
                )?,
                factory,
                write,
                target: None,
            })
        }
    }

    fn text_layout(&self, text: &str, format: &IDWriteTextFormat, width: f32, height: f32) -> Result<IDWriteTextLayout> {
        unsafe { self.write.CreateTextLayout(&HSTRING::from(text), format, width, height) }
    }

    fn task_format(&self, done: bool, is_detail: bool) -> &IDWriteTextFormat {
        match (done, is_detail) {
            (false, false) => &self.formats.title,
            (false, true) => &self.formats.detail,
            (true, false) => &self.formats.done_title,
            (true, true) => &self.formats.done_detail,
        }
    }

    pub fn measure(&self, text: &str, done: bool, is_detail: bool, width: f32) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        let fallback = if is_detail { 18.0 } else { 22.0 };
        match self.text_layout(text, self.task_format(done, is_detail), width, f32::MAX) {
            Ok(layout) if unsafe { layout.GetMetrics(&mut m) }.is_ok() => m.height,
            _ => fallback,
        }
    }

    fn target(&mut self) -> Result<ID2D1HwndRenderTarget> {
        unsafe {
            let mut rc = RECT::default();
            GetClientRect(self.hwnd, &mut rc)?;
            let size = D2D_SIZE_U { width: rc.right as u32, height: rc.bottom as u32 };
            let dpi = GetDpiForWindow(self.hwnd) as f32;
            if let Some(t) = &self.target {
                let old = t.GetPixelSize();
                if (old.width, old.height) != (size.width, size.height) {
                    t.Resize(&size)?;
                }
                t.SetDpi(dpi, dpi);
                return Ok(t.clone());
            }
            let t = self.factory.CreateHwndRenderTarget(
                // Software rendering keeps the GPU driver, and its memory, out of the process
                &D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, dpiX: dpi, dpiY: dpi, ..Default::default() },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: self.hwnd, pixelSize: size, ..Default::default() },
            )?;
            self.target = Some(t.clone());
            Ok(t)
        }
    }

    pub fn draw(&mut self, frame: &Frame) -> Result<()> {
        let target = self.target()?;
        let p = palette(frame.data.settings.paper);
        unsafe {
            target.BeginDraw();
            target.Clear(Some(&color(p.paper)));
            let brush = |c| target.CreateSolidColorBrush(&color(c), None);
            let painter = Painter { r: self, t: &target, text: brush(p.text)?, muted: brush(p.muted)?, line: brush(p.line)?, frame };
            let painted = painter.paint();
            let ended = target.EndDraw(None, None);
            if ended.as_ref().is_err_and(|e| e.code() == D2DERR_RECREATE_TARGET) {
                self.target = None;
            }
            painted.and(ended)
        }
    }
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    let c = |shift: u32| (rgb >> shift & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: c(16), g: c(8), b: c(0), a: 1.0 }
}

struct Painter<'a> {
    r: &'a Renderer,
    t: &'a ID2D1HwndRenderTarget,
    text: ID2D1SolidColorBrush,
    muted: ID2D1SolidColorBrush,
    line: ID2D1SolidColorBrush,
    frame: &'a Frame<'a>,
}

impl Painter<'_> {
    fn write(&self, text: &str, format: &IDWriteTextFormat, brush: &ID2D1SolidColorBrush, r: Rect) -> Result<()> {
        unsafe {
            let layout = self.r.text_layout(text, format, r.w, r.h)?;
            self.t.DrawTextLayout(v(r.x, r.y), &layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(())
    }

    fn rule(&self, y: f32, w: f32) {
        unsafe { self.t.DrawLine(v(0.0, y - 0.5), v(w, y - 0.5), &self.line, 1.0, None) }
    }

    fn paint(&self) -> Result<()> {
        let Frame { data, view, layout, .. } = self.frame;
        let f = &self.r.formats;
        let w = layout.list.w;
        self.write(&view.selected.heading(view.today), &f.title, &self.text, Rect::new(14.0, 6.0, w - 112.0, 22.0))?;
        self.write(&data.count_label(view.selected), &f.detail, &self.muted, Rect::new(14.0, 28.0, w - 112.0, 18.0))?;

        if let Some(c) = layout.calendar {
            self.rule(c.y, w);
            self.rule(c.y + c.h, w);
            self.write(&format!("Tháng {}, {}", view.month.1, view.month.0), &f.detail, &self.text, Rect::new(14.0, c.y + 9.0, 130.0, 18.0))?;
            let cell = (w - 20.0) / 7.0;
            for (i, name) in ["T2", "T3", "T4", "T5", "T6", "T7", "CN"].iter().enumerate() {
                self.write(name, &f.weekday, &self.muted, Rect::new(10.0 + cell * i as f32, c.y + 32.0, cell, 18.0))?;
            }
        }

        let hover = self.frame.mouse.and_then(|(x, y)| layout.hit(x, y));
        unsafe { self.t.PushAxisAlignedClip(&d2d(layout.list), D2D1_ANTIALIAS_MODE_ALIASED) };
        let rows = self.rows(hover);
        unsafe { self.t.PopAxisAlignedClip() };
        rows?;

        for (rect, hit) in &layout.hits {
            self.control(*rect, *hit, hover == Some(*hit))?;
        }
        if let Some(form) = layout.form {
            self.write(self.frame.form_error, &f.detail, &self.text, Rect::new(14.0, form.y + 37.0, w - 28.0, 18.0))?;
        }
        Ok(())
    }

    fn rows(&self, hover: Option<Hit>) -> Result<()> {
        let Frame { data, layout, .. } = self.frame;
        for row in &layout.rows {
            if row.rect.y + row.rect.h < layout.list.y || row.rect.y > layout.list.y + layout.list.h {
                continue;
            }
            let Some(task) = data.tasks.iter().find(|t| t.id == row.id) else { continue };
            unsafe {
                if hover == Some(Hit::Edit(row.id)) {
                    let r = Rect::new(42.0, row.rect.y + 2.0, row.title.w + 8.0, row.rect.h - 4.0);
                    self.t.FillRoundedRectangle(&rounded(r, 4.0), &self.line);
                }
                let (cx, cy) = (14.0, row.rect.y + 9.0);
                let edge = if task.done { &self.line } else { &self.muted };
                self.t.DrawRoundedRectangle(&rounded(Rect::new(cx + 0.75, cy + 0.75, 16.5, 16.5), 4.0), edge, 1.5, None);
                if task.done {
                    self.t.SetTransform(&Matrix3x2::translation(cx, cy));
                    self.t.DrawGeometry(&self.r.tick, &self.muted, 2.0, &self.r.round);
                    self.t.SetTransform(&Matrix3x2::identity());
                }
            }
            let brush = if task.done { &self.muted } else { &self.text };
            let title = self.r.text_layout(&task.title, self.r.task_format(task.done, false), row.title.w, row.title.h)?;
            unsafe { self.t.DrawTextLayout(v(row.title.x, row.title.y), &title, brush, D2D1_DRAW_TEXT_OPTIONS_NONE) };
            if let Some(r) = row.detail {
                let brush = if hover == Some(Hit::Edit(row.id)) { brush } else { &self.muted };
                self.write(&task.detail, self.r.task_format(task.done, true), brush, r)?;
            }
            if task.done {
                let progress = self.frame.strike.filter(|s| s.0 == task.id).map_or(1.0, |s| s.1);
                self.strike(&title, task.title.encode_utf16().count() as u32, row.title, progress)?;
            }
        }
        Ok(())
    }

    fn strike(&self, title: &IDWriteTextLayout, len: u32, at: Rect, progress: f32) -> Result<()> {
        unsafe {
            let mut count = 0;
            // The first call only reports how many rectangles there are
            let _ = title.HitTestTextRange(0, len, at.x, at.y, None, &mut count);
            let mut lines = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            title.HitTestTextRange(0, len, at.x, at.y, Some(&mut lines), &mut count)?;
            for l in lines.iter().filter(|l| l.width > 0.0) {
                let clip = Rect::new(l.left - 1.0, l.top, (l.width + 2.0) * progress, l.height);
                self.t.PushAxisAlignedClip(&d2d(clip), D2D1_ANTIALIAS_MODE_ALIASED);
                let m = Matrix3x2 { m11: l.width / 200.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: l.left, m32: l.top + l.height / 2.0 - 9.0 };
                let scaled = self.r.factory.CreateTransformedGeometry(&self.r.strike, &m)?;
                self.t.DrawGeometry(&scaled, &self.muted, 1.6, &self.r.round);
                self.t.PopAxisAlignedClip();
            }
        }
        Ok(())
    }

    fn control(&self, r: Rect, hit: Hit, hover: bool) -> Result<()> {
        let Frame { data, view, .. } = self.frame;
        let f = &self.r.formats;
        let pressed = match hit {
            Hit::Calendar => view.calendar,
            Hit::Pin => data.settings.pinned,
            Hit::Save => true,
            Hit::Day(d) => d == view.selected,
            _ => false,
        };
        let is_row = matches!(hit, Hit::Check(_) | Hit::Edit(_) | Hit::Delete(_));
        if (pressed || hover) && !matches!(hit, Hit::Check(_) | Hit::Edit(_) | Hit::Field(_)) {
            unsafe { self.t.FillRoundedRectangle(&rounded(if matches!(hit, Hit::Day(_)) { inset(r, 1.0) } else { r }, 4.0), &self.line) };
        }
        let strong = if pressed || hover { &self.text } else { &self.muted };
        let icon = |glyph: &str| self.write(glyph, &f.icon, strong, r);
        match hit {
            Hit::Calendar => icon("\u{E787}")?,
            Hit::Pin => icon("\u{E718}")?,
            Hit::Menu => icon("\u{E712}")?,
            Hit::PrevMonth => icon("\u{E76B}")?,
            Hit::NextMonth => icon("\u{E76C}")?,
            Hit::Delete(id) => {
                let row_hover = self.frame.mouse.and_then(|(x, y)| self.frame.layout.row_at(x, y)) == Some(id);
                if row_hover || self.frame.focus == Some(hit) {
                    icon("\u{E711}")?;
                }
            }
            Hit::Today => self.write("Hôm nay", &f.button, &self.text, r)?,
            Hit::Cancel => self.write("Huỷ", &f.button, &self.text, r)?,
            Hit::Save => self.write("Lưu", &f.button, &self.text, r)?,
            Hit::Add => {
                self.write("\u{E710}", &f.icon, strong, Rect { w: 32.0, ..r })?;
                self.write("Thêm việc", &f.button, &self.text, Rect::new(r.x + 28.0, r.y, r.w - 36.0, r.h))?;
            }
            Hit::Day(d) => self.day(r, d)?,
            Hit::Field(_) => unsafe {
                self.t.DrawRoundedRectangle(&rounded(inset(r, 0.5), 4.0), &self.muted, 1.0, None);
            },
            Hit::Check(_) | Hit::Edit(_) => {}
        }
        if self.frame.focus == Some(hit) && !matches!(hit, Hit::Field(_)) {
            let by = if is_row { 0.0 } else { 1.0 };
            unsafe { self.t.DrawRoundedRectangle(&rounded(inset(r, by), 4.0), &self.text, 2.0, None) };
        }
        Ok(())
    }

    fn day(&self, r: Rect, d: Date) -> Result<()> {
        if d == self.frame.view.today {
            unsafe { self.t.DrawRoundedRectangle(&rounded(inset(r, 1.75), 4.0), &self.text, 1.5, None) };
        }
        self.write(&d.d.to_string(), &self.r.formats.button, &self.text, Rect { h: 26.0, ..r })?;
        let tasks = self.frame.data.for_day(d, None);
        let dots = tasks.len().min(4);
        let left = r.x + r.w / 2.0 - (dots as f32 * 7.0 - 2.0) / 2.0;
        for (i, task) in tasks.iter().take(4).enumerate() {
            let at = |radius| D2D1_ELLIPSE { point: v(left + 2.5 + 7.0 * i as f32, r.y + 27.0), radiusX: radius, radiusY: radius };
            unsafe {
                if task.done {
                    self.t.DrawEllipse(&at(2.0), &self.muted, 1.0, None);
                } else {
                    self.t.FillEllipse(&at(2.5), &self.text);
                }
            }
        }
        Ok(())
    }
}
