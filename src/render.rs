use crate::date::Date;
use crate::layout::{CODE_PAD, Hit, LEGEND, Layout, Rect, STEP_CLOSED, Style, View, is_late};
use crate::look::{Look, THEMES, TextSize, palette};
use crate::store::Data;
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

pub struct Frame<'a> {
    pub data: &'a Data,
    pub view: &'a View,
    pub layout: &'a Layout,
    pub mouse: Option<(f32, f32)>,
    pub focus: Option<Hit>,
    /// Task id and progress 0..=1 of the running strike animation
    pub strike: Option<(u64, f32)>,
    pub form_error: &'a str,
    /// Command just copied
    pub copied: Option<Hit>,
}

struct Formats {
    /// Title and detail sizes of everything outside the list
    heading: IDWriteTextFormat,
    label: IDWriteTextFormat,
    title: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    done_title: IDWriteTextFormat,
    done_detail: IDWriteTextFormat,
    step: IDWriteTextFormat,
    done_step: IDWriteTextFormat,
    code: IDWriteTextFormat,
    /// 13 px, centered both ways
    button: IDWriteTextFormat,
    /// Semibold `button`
    strong: IDWriteTextFormat,
    weekday: IDWriteTextFormat,
    legend: IDWriteTextFormat,
    /// Small enough for the longest theme name
    swatch: IDWriteTextFormat,
    icon: IDWriteTextFormat,
}

pub struct Renderer {
    hwnd: HWND,
    factory: ID2D1Factory,
    write: IDWriteFactory5,
    hand: IDWriteFontCollection,
    look: (TextSize, bool),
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

fn hand_font(write: &IDWriteFactory5) -> Result<IDWriteFontCollection> {
    unsafe {
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let file = loader.CreateInMemoryFontFileReference(write, HAND_FONT.as_ptr() as *const c_void, HAND_FONT.len() as u32, None)?;
        let builder = write.CreateFontSetBuilder()?;
        builder.AddFontFile(&file)?;
        let hand = write.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
        hand.cast()
    }
}

fn formats(write: &IDWriteFactory5, hand: &IDWriteFontCollection, (size, handwritten): (TextSize, bool)) -> Result<Formats> {
    let k = match size {
        TextSize::Small => 13.0 / 15.0,
        TextSize::Medium => 1.0,
        TextSize::Large => 18.0 / 15.0,
    };
    unsafe {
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
        let list = |weight, size: f32, line: f32| make(ui, None, weight, size * k, (line * k).round());
        let done = |written: f32, plain, line: f32| {
            if handwritten { make(w!("Patrick Hand"), Some(hand), 400, written * k, (line * k).round()) } else { list(400, plain, line) }
        };
        let icon = centered(make(w!("Segoe Fluent Icons"), None, 400, 14.0, 16.0)?)?;
        icon.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_DEFAULT, 0.0, 0.0)?;
        let swatch = centered(make(ui, None, 600, 11.0, 14.0)?)?;
        swatch.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        Ok(Formats {
            heading: make(ui, None, 500, 15.0, 22.0)?,
            label: make(ui, None, 400, 13.0, 18.0)?,
            title: list(500, 15.0, 22.0)?,
            detail: list(400, 13.0, 18.0)?,
            done_title: done(17.0, 15.0, 22.0)?,
            done_detail: done(15.0, 13.0, 18.0)?,
            step: list(400, 14.0, 20.0)?,
            done_step: done(16.0, 14.0, 20.0)?,
            code: make(w!("Consolas"), None, 400, 12.0 * k, (17.0 * k).round())?,
            swatch,
            strong: centered(make(ui, None, 600, 13.0, 18.0)?)?,
            legend: make(ui, None, 400, 12.0, 16.0)?,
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
            let hand = hand_font(&write)?;
            let look = (TextSize::Medium, true);
            Ok(Renderer {
                hwnd,
                formats: formats(&write, &hand, look)?,
                hand,
                look,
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

    pub fn set_look(&mut self, look: &Look) -> Result<()> {
        let look = (look.size, look.hand);
        if look != self.look {
            self.formats = formats(&self.write, &self.hand, look)?;
            self.look = look;
        }
        Ok(())
    }

    fn text_layout(&self, text: &str, format: &IDWriteTextFormat, width: f32, height: f32) -> Result<IDWriteTextLayout> {
        unsafe { self.write.CreateTextLayout(&HSTRING::from(text), format, width, height) }
    }

    fn format(&self, style: Style) -> &IDWriteTextFormat {
        match style {
            Style::Title => &self.formats.title,
            Style::Detail => &self.formats.detail,
            Style::DoneTitle => &self.formats.done_title,
            Style::DoneDetail => &self.formats.done_detail,
            Style::Step => &self.formats.step,
            Style::DoneStep => &self.formats.done_step,
            Style::Code => &self.formats.code,
        }
    }

    pub fn measure(&self, text: &str, style: Style, width: f32) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        match self.text_layout(text, self.format(style), width, f32::MAX) {
            Ok(layout) if unsafe { layout.GetMetrics(&mut m) }.is_ok() => m.height,
            _ => 22.0,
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
        let p = palette(frame.data.settings.look.colors);
        unsafe {
            target.BeginDraw();
            target.Clear(Some(&color(p.paper)));
            let brush = |c| target.CreateSolidColorBrush(&color(c), None);
            let painter = Painter { r: self, t: &target, text: brush(p.text)?, muted: brush(p.muted)?, line: brush(p.line)?,
                band: brush(p.band)?, paper: brush(p.paper)?, accent: brush(p.accent)?, on_accent: brush(p.on_accent)?, late: brush(p.late)?, frame };
            let painted = painter.paint();
            let ended = target.EndDraw(None, None);
            if ended.as_ref().is_err_and(|e| e.code() == D2DERR_RECREATE_TARGET) {
                self.target = None;
            }
            painted.and(ended)
        }
    }
}

fn utf16_len(s: &str) -> u32 {
    s.encode_utf16().count() as u32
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
    band: ID2D1SolidColorBrush,
    paper: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    on_accent: ID2D1SolidColorBrush,
    late: ID2D1SolidColorBrush,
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
        let (heading, label) = match &view.import {
            None if view.settings.is_some() => ("Cài đặt".into(), String::new()),
            Some(import) => ("Nhập từ file .md".into(), import.file.clone()),
            None => (view.selected.heading(view.today), data.count_label(view.selected)),
        };
        self.write(&heading, &f.heading, &self.text, Rect::new(14.0, 6.0, w - 112.0, 22.0))?;
        let label_rect = Rect::new(14.0, 28.0, w - 112.0, 18.0);
        unsafe { self.t.PushAxisAlignedClip(&d2d(label_rect), D2D1_ANTIALIAS_MODE_ALIASED) };
        let written = self.write(&label, &f.label, &self.muted, label_rect);
        unsafe { self.t.PopAxisAlignedClip() };
        written?;

        if let Some(c) = layout.calendar {
            self.rule(c.y, w);
            self.rule(c.y + c.h, w);
            self.write(&format!("Tháng {}, {}", view.month.1, view.month.0), &f.label, &self.text, Rect::new(14.0, c.y + 9.0, 130.0, 18.0))?;
            let cell = (w - 20.0) / 7.0;
            for (i, name) in ["T2", "T3", "T4", "T5", "T6", "T7", "CN"].iter().enumerate() {
                self.write(name, &f.weekday, &self.muted, Rect::new(10.0 + cell * i as f32, c.y + 32.0, cell, 18.0))?;
            }
            self.past_days();
            for (i, r) in layout.legend.iter().enumerate() {
                let mark = Rect::new(r.x, r.y + 2.0, 12.0, 12.0);
                unsafe {
                    match i {
                        0 => self.t.FillRoundedRectangle(&rounded(mark, 3.0), &self.band),
                        1 => self.t.FillRoundedRectangle(&rounded(mark, 3.0), &self.accent),
                        2 => self.t.DrawRoundedRectangle(&rounded(inset(mark, 1.0), 3.0), &self.text, 2.0, None),
                        _ => self.t.FillRoundedRectangle(&rounded(Rect::new(r.x, r.y + 6.0, 12.0, 4.0), 2.0), &self.late),
                    }
                }
                self.write(LEGEND[i].0, &f.legend, &self.muted, Rect::new(r.x + 17.0, r.y, r.w, r.h))?;
            }
        }

        let hover = self.frame.mouse.and_then(|(x, y)| layout.hit(x, y));
        unsafe { self.t.PushAxisAlignedClip(&d2d(layout.list), D2D1_ANTIALIAS_MODE_ALIASED) };
        let rows = self.rows(hover).and_then(|_| self.settings(hover));
        unsafe { self.t.PopAxisAlignedClip() };
        rows?;

        for (rect, hit) in &layout.hits {
            self.control(*rect, *hit, hover == Some(*hit))?;
        }
        if let Some(form) = layout.form {
            if view.import.is_some() {
                self.write("Đặt cho ngày", &f.label, &self.text, Rect::new(14.0, form.y + 13.0, 94.0, 18.0))?;
            }
            self.write(self.frame.form_error, &f.label, &self.text, Rect::new(14.0, form.y + 37.0, w - 28.0, 18.0))?;
        }
        Ok(())
    }

    /// One band per week behind the days before today.
    fn past_days(&self) {
        let today = self.frame.view.today;
        let past: Vec<_> = self.frame.layout.hits.iter().filter(|(_, h)| matches!(h, Hit::Day(d) if *d < today)).map(|(r, _)| *r).collect();
        for week in past.chunk_by(|a, b| a.y == b.y) {
            let (first, last) = (week[0], week[week.len() - 1]);
            let band = Rect { w: last.x + last.w - first.x, ..first };
            unsafe { self.t.FillRoundedRectangle(&rounded(inset(band, 1.0), 6.0), &self.band) };
        }
    }

    fn settings(&self, hover: Option<Hit>) -> Result<()> {
        let Frame { data, layout, .. } = self.frame;
        let (f, look) = (&self.r.formats, &data.settings.look);
        for label in &layout.labels {
            let brush = if label.muted { &self.muted } else { &self.text };
            let Some(style) = label.sample else {
                self.write(&label.text, &f.label, brush, label.rect)?;
                continue;
            };
            let text = self.r.text_layout(&label.text, self.r.format(style), label.rect.w, label.rect.h)?;
            unsafe { self.t.DrawTextLayout(v(label.rect.x, label.rect.y), &text, brush, D2D1_DRAW_TEXT_OPTIONS_NONE) };
            if style == Style::DoneTitle {
                self.strike(&text, utf16_len(&label.text), label.rect, 1.0)?;
            }
        }
        let brush = |c| unsafe { self.t.CreateSolidColorBrush(&color(c), None) };
        for (r, hit) in &layout.panel {
            let edge = if hover == Some(*hit) { &self.text } else { &self.muted };
            let segment = |text: &str, on: bool| {
                unsafe {
                    if on {
                        self.t.FillRectangle(&d2d(*r), &self.accent);
                    }
                    self.t.DrawRectangle(&d2d(inset(*r, 0.5)), edge, 1.0, None);
                }
                self.write(text, &f.button, if on { &self.on_accent } else { &self.text }, *r)
            };
            match *hit {
                Hit::Theme(i) => {
                    let (name, c) = THEMES[i];
                    unsafe {
                        self.t.FillRoundedRectangle(&rounded(*r, 5.0), &brush(c.paper)?);
                        self.t.FillRectangle(&d2d(Rect::new(r.x + 4.0, r.y + r.h - 7.0, r.w - 8.0, 4.0)), &brush(c.accent)?);
                        let on = c == look.colors;
                        self.t.DrawRoundedRectangle(&rounded(inset(*r, if on { 1.0 } else { 0.5 }), 5.0), if on { &self.text } else { edge }, if on { 2.0 } else { 1.0 }, None);
                    }
                    self.write(name, &f.swatch, &brush(c.text)?, Rect { h: r.h - 6.0, ..*r })?;
                }
                Hit::Color(i) => unsafe {
                    let c = [look.colors.paper, look.colors.text, look.colors.accent][i];
                    self.t.FillRoundedRectangle(&rounded(*r, 4.0), &brush(c)?);
                    self.t.DrawRoundedRectangle(&rounded(inset(*r, 0.5), 4.0), edge, 1.0, None);
                },
                Hit::Size(size) => {
                    let name = match size {
                        TextSize::Small => "Nhỏ",
                        TextSize::Medium => "Vừa",
                        TextSize::Large => "Lớn",
                    };
                    segment(name, look.size == size)?;
                }
                Hit::Hand(hand) => segment(if hand { "Viết tay" } else { "Chữ thường" }, look.hand == hand)?,
                Hit::Opacity => unsafe {
                    let track = Rect::new(r.x + 8.0, r.y + 12.0, r.w - 16.0, 4.0);
                    let at = track.x + track.w * (look.opacity as f32 - 60.0) / 40.0;
                    self.t.FillRoundedRectangle(&rounded(track, 2.0), &self.line);
                    self.t.FillRoundedRectangle(&rounded(Rect { w: at - track.x, ..track }, 2.0), &self.accent);
                    let thumb = D2D1_ELLIPSE { point: v(at, r.y + 14.0), radiusX: 7.0, radiusY: 7.0 };
                    self.t.FillEllipse(&thumb, &self.accent);
                    self.t.DrawEllipse(&thumb, &self.text, 1.0, None);
                },
                _ => {}
            }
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
            let hovered = hover == Some(Hit::Expand(row.id)) || (hover == Some(Hit::Edit(row.id)) && row.title.w > layout.list.w - 100.0);
            if hovered {
                let height = row.title.h + row.detail.as_ref().map_or(0.0, |d| d.1.h) + 8.0;
                let r = Rect::new(42.0, row.title.y - 4.0, row.title.w + 8.0, height);
                unsafe { self.t.FillRoundedRectangle(&rounded(r, 4.0), &self.line) };
            }
            self.checkbox(Rect::new(14.0, row.rect.y + 9.0, 18.0, 18.0), task.done);
            let (brush, title, detail) = if task.done {
                (&self.muted, Style::DoneTitle, Style::DoneDetail)
            } else {
                (&self.text, Style::Title, Style::Detail)
            };
            let title = self.r.text_layout(&task.title, self.r.format(title), row.title.w, row.title.h)?;
            unsafe { self.t.DrawTextLayout(v(row.title.x, row.title.y), &title, brush, D2D1_DRAW_TEXT_OPTIONS_NONE) };
            if let Some((text, r)) = &row.detail {
                self.write(text, self.r.format(detail), if hovered { brush } else { &self.muted }, *r)?;
            }
            if task.done {
                let progress = self.frame.strike.filter(|s| s.0 == task.id).map_or(1.0, |s| s.1);
                self.strike(&title, utf16_len(&task.title), row.title, progress)?;
            }
        }
        for (i, (row, pick)) in layout.picks.iter().zip(self.frame.view.import.iter().flat_map(|import| &import.picks)).enumerate() {
            if hover == Some(Hit::Pick(i)) {
                unsafe { self.t.FillRoundedRectangle(&rounded(row.rect, 4.0), &self.line) };
            }
            self.checkbox(Rect::new(14.0, row.rect.y + 9.0, 18.0, 18.0), pick.on);
            self.write(&pick.title, &self.r.formats.title, &self.text, row.title)?;
            self.write(&pick.label, &self.r.formats.detail, if hover == Some(Hit::Pick(i)) { &self.text } else { &self.muted }, row.label)?;
        }
        for step in &layout.steps {
            self.checkbox(step.check, step.done);
            let (brush, style) = if step.done { (&self.muted, Style::DoneStep) } else { (&self.text, Style::Step) };
            let text = self.r.text_layout(&step.title, self.r.format(style), step.rect.w, step.rect.h)?;
            unsafe { self.t.DrawTextLayout(v(step.rect.x, step.rect.y), &text, brush, D2D1_DRAW_TEXT_OPTIONS_NONE) };
            if step.done {
                let arrow = if step.note.is_some() { utf16_len(STEP_CLOSED) } else { 0 };
                self.strike(&text, utf16_len(&step.title) - arrow, step.rect, 1.0)?;
            }
        }
        for note in &layout.notes {
            if note.code {
                unsafe { self.t.FillRoundedRectangle(&rounded(note.rect, 4.0), &self.band) };
                let r = Rect::new(note.rect.x + 8.0, note.rect.y + 6.0, note.rect.w - CODE_PAD, note.rect.h - 12.0);
                self.write(&note.text, &self.r.formats.code, &self.text, r)?;
            } else {
                self.write(&note.text, &self.r.formats.detail, &self.text, note.rect)?;
            }
        }
        Ok(())
    }

    fn checkbox(&self, r: Rect, done: bool) {
        let edge = if done { &self.line } else { &self.muted };
        unsafe {
            self.t.DrawRoundedRectangle(&rounded(inset(r, 0.75), 4.0), edge, 1.5, None);
            if done {
                let k = r.w / 18.0;
                self.t.SetTransform(&Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: r.x, m32: r.y });
                self.t.DrawGeometry(&self.r.tick, &self.accent, 2.0, &self.r.round);
                self.t.SetTransform(&Matrix3x2::identity());
            }
        }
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
            _ => false,
        };
        let pencil = matches!(hit, Hit::Edit(_)) && r.w <= 28.0;
        let is_row = matches!(hit, Hit::Check(_) | Hit::Edit(_) | Hit::Delete(_) | Hit::Expand(_));
        if (pressed || hover) && (pencil || !matches!(hit, Hit::Check(_) | Hit::Edit(_) | Hit::Expand(_) | Hit::Step(..) | Hit::Note(..) | Hit::Pick(_) | Hit::Field(_)
            | Hit::Theme(_) | Hit::Color(_) | Hit::Size(_) | Hit::Hand(_) | Hit::Opacity)) && hit != Hit::Day(view.today) {
            let fill = if hit == Hit::Save { &self.accent } else { &self.line };
            unsafe { self.t.FillRoundedRectangle(&rounded(if matches!(hit, Hit::Day(_)) { inset(r, 1.0) } else { r }, 4.0), fill) };
        }
        let strong = if pressed || hover { &self.text } else { &self.muted };
        let icon = |glyph: &str| self.write(glyph, &f.icon, strong, r);
        match hit {
            Hit::Calendar => icon("\u{E787}")?,
            Hit::Pin => icon("\u{E718}")?,
            Hit::Menu => icon("\u{E712}")?,
            Hit::PrevMonth => icon("\u{E76B}")?,
            Hit::NextMonth => icon("\u{E76C}")?,
            Hit::Copy(..) if r.h < 20.0 => {}
            Hit::Copy(..) => icon(if self.frame.copied == Some(hit) { "\u{E73E}" } else { "\u{E8C8}" })?,
            Hit::Edit(_) if !pencil => {}
            Hit::Delete(id) | Hit::Edit(id) => {
                let row_hover = self.frame.mouse.and_then(|(x, y)| self.frame.layout.row_at(x, y)) == Some(id);
                if row_hover || self.frame.focus == Some(hit) {
                    icon(if pencil { "\u{E70F}" } else { "\u{E711}" })?;
                }
            }
            Hit::Today => self.write("Hôm nay", &f.button, &self.text, r)?,
            Hit::Cancel => self.write("Huỷ", &f.button, &self.text, r)?,
            Hit::Save => {
                let text = match &view.import {
                    Some(import) if import.chosen() > 0 => format!("Nhập {} việc", import.chosen()),
                    Some(_) => "Nhập".into(),
                    None => "Lưu".into(),
                };
                self.write(&text, &f.button, &self.on_accent, r)?;
            }
            Hit::Import => icon("\u{E8B5}")?,
            Hit::Add => icon("\u{E710}")?,
            Hit::Day(d) => self.day(r, d)?,
            Hit::Field(_) => unsafe {
                self.t.DrawRoundedRectangle(&rounded(inset(r, 0.5), 4.0), &self.muted, 1.0, None);
            },
            Hit::Check(_) | Hit::Expand(_) | Hit::Step(..) | Hit::Note(..) | Hit::Pick(_) => {}
            Hit::Theme(_) | Hit::Color(_) | Hit::Size(_) | Hit::Hand(_) | Hit::Opacity => {}
        }
        if self.frame.focus == Some(hit) && !matches!(hit, Hit::Field(_)) {
            let by = if is_row { 0.0 } else { 1.0 };
            unsafe { self.t.DrawRoundedRectangle(&rounded(inset(r, by), 4.0), &self.text, 2.0, None) };
        }
        Ok(())
    }

    fn day(&self, r: Rect, d: Date) -> Result<()> {
        let Frame { data, view, .. } = self.frame;
        let f = &self.r.formats;
        let (today, late) = (d == view.today, is_late(data, view.today, d));
        let selected = d == view.selected;
        unsafe {
            if today {
                self.t.FillRoundedRectangle(&rounded(inset(r, 1.0), 6.0), &self.accent);
                if selected {
                    self.t.DrawRoundedRectangle(&rounded(inset(r, 3.5), 4.0), &self.paper, 1.5, None);
                }
            }
            if selected {
                self.t.DrawRoundedRectangle(&rounded(inset(r, 2.0), 6.0), &self.text, 2.0, None);
            }
        }
        let past = d < view.today && !late;
        let ink = if today { &self.on_accent } else { &self.text };
        self.write(&d.d.to_string(), if past { &f.button } else { &f.strong }, if past { &self.muted } else { ink }, Rect { h: 26.0, ..r })?;

        let tasks = data.for_day(d, None);
        let width = |done: bool| if late && !done { 12.0 } else { 5.0 };
        let shown = &tasks[..tasks.len().min(if late { 2 } else { 4 })];
        let total = shown.iter().map(|t| width(t.done) + 2.0).sum::<f32>() - 2.0;
        let mut x = r.x + (r.w - total) / 2.0;
        for task in shown {
            let at = |radius| D2D1_ELLIPSE { point: v(x + 2.5, r.y + 27.0), radiusX: radius, radiusY: radius };
            unsafe {
                if task.done {
                    self.t.DrawEllipse(&at(2.0), if today { ink } else { &self.muted }, 1.0, None);
                } else if late {
                    self.t.FillRoundedRectangle(&rounded(Rect::new(x, r.y + 25.0, 12.0, 4.0), 2.0), &self.late);
                } else {
                    self.t.FillEllipse(&at(2.5), ink);
                }
            }
            x += width(task.done) + 2.0;
        }
        Ok(())
    }
}
