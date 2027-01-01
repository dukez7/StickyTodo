use crate::date::{Date, days_in_month};
use crate::import::Import;
use crate::look::{Look, THEMES, TextSize, warning};
use crate::steps::{self, Block};
use crate::store::Data;

pub const HEADER: f32 = 52.0;
const ADD_AREA: f32 = 42.0;
const FORM_AREA: f32 = 150.0;
/// Extra height of the detail box while it holds more than two lines
const TALL: f32 = 100.0;
const IMPORT_AREA: f32 = 100.0;
const SETTINGS_AREA: f32 = 46.0;
const BUTTON: f32 = 28.0;
const DAY_HEIGHT: f32 = 36.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    fn clip_y(self, to: Rect) -> Option<Rect> {
        let top = self.y.max(to.y);
        let bottom = (self.y + self.h).min(to.y + to.h);
        (bottom > top).then_some(Rect { y: top, h: bottom - top, ..self })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Calendar,
    Pin,
    Menu,
    PrevMonth,
    NextMonth,
    Today,
    Day(Date),
    Check(u64),
    Edit(u64),
    Delete(u64),
    /// Opens or closes a task's steps
    Expand(u64),
    /// Checkbox of the step on this line of the task's detail
    Step(u64, usize),
    /// Opens or closes that step's note
    Note(u64, usize),
    /// Command number n of an open note, or of the text before the steps (no line)
    Copy(u64, Option<usize>, usize),
    Add,
    Import,
    /// Checkbox of a section in the import list
    Pick(usize),
    /// Settings: a ready-made set of colors
    Theme(usize),
    /// Settings: 0 paper, 1 text, 2 accent
    Color(usize),
    Size(TextSize),
    /// Settings: whether done tasks are handwritten
    Hand(bool),
    Opacity,
    /// Native form control, by its place in the form
    Field(usize),
    Cancel,
    Save,
}

/// Text styles, shared by measuring and drawing
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Title,
    Detail,
    DoneTitle,
    DoneDetail,
    Step,
    DoneStep,
    Code,
}

pub type Measure<'a> = &'a dyn Fn(&str, Style, f32) -> f32;

pub struct View {
    pub today: Date,
    pub selected: Date,
    pub month: (i32, u32),
    pub calendar: bool,
    pub form: bool,
    pub tall_form: bool,
    pub scroll: f32,
    /// Task kept in its old place while its tick animation runs
    pub hold: Option<u64>,
    pub expanded: Vec<u64>,
    /// The one open note: task and step line
    pub note: Option<(u64, usize)>,
    /// Shown in place of the day's tasks; `form` is set too
    pub import: Option<Import>,
    /// The look to go back to while the settings panel is open; `form` is set too
    pub settings: Option<Look>,
}

/// A line of text in the settings panel; samples use the list's own styles
pub struct Label {
    pub rect: Rect,
    pub text: String,
    pub muted: bool,
    pub sample: Option<Style>,
}

pub struct Row {
    pub id: u64,
    pub rect: Rect,
    pub title: Rect,
    /// The detail, or the progress line of a task with steps
    pub detail: Option<(String, Rect)>,
}

pub struct StepRow {
    pub check: Rect,
    pub rect: Rect,
    pub title: String,
    pub done: bool,
    /// Whether the note is open; None when the step has none
    pub note: Option<bool>,
}

pub struct NoteRow {
    pub rect: Rect,
    pub text: String,
    pub code: bool,
}

/// A section in the import list, in its own order
pub struct PickRow {
    pub rect: Rect,
    pub title: Rect,
    pub label: Rect,
}

pub struct Layout {
    /// Visible targets only
    pub hits: Vec<(Rect, Hit)>,
    /// Every target in Tab order, including rows scrolled out of view
    pub order: Vec<(Rect, Hit)>,
    pub rows: Vec<Row>,
    pub steps: Vec<StepRow>,
    pub notes: Vec<NoteRow>,
    pub picks: Vec<PickRow>,
    /// Settings controls, unclipped
    pub panel: Vec<(Rect, Hit)>,
    pub labels: Vec<Label>,
    /// Calendar legend entries, in the order of `LEGEND`
    pub legend: Vec<Rect>,
    pub list: Rect,
    pub calendar: Option<Rect>,
    pub form: Option<Rect>,
    /// Boxes of the native form controls, borders included
    pub fields: Vec<Rect>,
    pub scroll: f32,
    pub max_scroll: f32,
    pub wanted_height: f32,
}

impl Layout {
    fn push(&mut self, rect: Rect, hit: Hit) {
        self.hits.push((rect, hit));
        self.order.push((rect, hit));
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h)
    }

    pub fn row_at(&self, x: f32, y: f32) -> Option<u64> {
        let row = self.rows.iter().find(|r| r.rect.contains(x, y));
        row.filter(|_| self.list.contains(x, y)).map(|r| r.id)
    }
}

pub fn build(data: &Data, view: &View, size: (f32, f32), measure: Measure) -> Layout {
    let (w, h) = size;
    let mut l = Layout {
        hits: vec![],
        order: vec![],
        rows: vec![],
        steps: vec![],
        notes: vec![],
        picks: vec![],
        panel: vec![],
        labels: vec![],
        legend: vec![],
        list: Rect::new(0.0, HEADER, w, 0.0),
        calendar: None,
        form: None,
        fields: vec![],
        scroll: 0.0,
        max_scroll: 0.0,
        wanted_height: HEADER,
    };
    for (i, hit) in [Hit::Calendar, Hit::Pin, Hit::Menu].into_iter().enumerate() {
        l.push(Rect::new(w - 94.0 + 30.0 * i as f32, 12.0, BUTTON, BUTTON), hit);
    }
    if data.settings.folded {
        return l;
    }

    let mut top = HEADER;
    if view.calendar {
        top += calendar(&mut l, data, view, w);
    }
    top += 4.0;

    let mut targets = vec![];
    let mut content = 0.0;
    for (i, pick) in view.import.iter().flat_map(|import| &import.picks).enumerate() {
        let width = w - 60.0;
        let title = Rect::new(46.0, content + 6.0, width, measure(&pick.title, Style::Title, width));
        let label = Rect::new(46.0, title.y + title.h, width, measure(&pick.label, Style::Detail, width));
        let rect = Rect::new(8.0, content, w - 16.0, title.h + label.h + 12.0);
        targets.push((rect, Hit::Pick(i)));
        content += rect.h;
        l.picks.push(PickRow { rect, title, label });
    }
    if view.settings.is_some() {
        content = settings(&mut l, &data.settings.look, measure);
        targets.clone_from(&l.panel);
    }
    let tasks = if view.form && (view.import.is_some() || view.settings.is_some()) { vec![] } else { data.for_day(view.selected, view.hold) };
    for task in tasks {
        let (intro, steps) = steps::parse(&task.detail);
        let text_width = if steps.is_empty() { w - 96.0 } else { w - 126.0 };
        let (title_style, detail_style) = if task.done { (Style::DoneTitle, Style::DoneDetail) } else { (Style::Title, Style::Detail) };
        let open = view.expanded.contains(&task.id);
        let detail = if steps.is_empty() { task.detail.clone() } else { one_line(progress(&steps, open), &|t| measure(t, detail_style, text_width)) };
        let title_h = measure(&task.title, title_style, text_width);
        let detail_h = if detail.is_empty() { 0.0 } else { measure(&detail, detail_style, text_width) };
        let height = (title_h + detail_h + 12.0).max(DAY_HEIGHT);
        let y = content;
        let body = Rect::new(42.0, y + 4.0, text_width + 8.0, height - 8.0);
        targets.push((Rect::new(8.0, y + 3.0, 30.0, 30.0), Hit::Check(task.id)));
        if steps.is_empty() {
            targets.push((body, Hit::Edit(task.id)));
        } else {
            targets.push((body, Hit::Expand(task.id)));
            targets.push((Rect::new(w - 66.0, y + 4.0, BUTTON, BUTTON), Hit::Edit(task.id)));
        }
        targets.push((Rect::new(w - 36.0, y + 4.0, BUTTON, BUTTON), Hit::Delete(task.id)));
        content += height;

        if open && !steps.is_empty() {
            notes(&mut l, &mut targets, &mut content, intro, (task.id, None), measure);
            for step in steps {
                let style = if step.done { Style::DoneStep } else { Style::Step };
                let is_open = view.note == Some((task.id, step.line));
                let note = (!step.note.is_empty()).then_some(is_open);
                let title = step.title + note.map_or("", |open| if open { STEP_OPEN } else { STEP_CLOSED });
                let rect = Rect::new(STEP_X, content + 3.0, w - STEP_X - 14.0, measure(&title, style, w - STEP_X - 14.0));
                targets.push((Rect::new(42.0, content, 24.0, 26.0), Hit::Step(task.id, step.line)));
                if note.is_some() {
                    targets.push((Rect::new(rect.x - 4.0, content, rect.w + 8.0, rect.h + 6.0), Hit::Note(task.id, step.line)));
                }
                l.steps.push(StepRow { check: Rect::new(46.0, content + 5.0, 16.0, 16.0), rect, title, done: step.done, note });
                content += rect.h + 6.0;
                if is_open {
                    notes(&mut l, &mut targets, &mut content, step.note, (task.id, Some(step.line)), measure);
                }
            }
            content += 4.0;
        }
        l.rows.push(Row {
            id: task.id,
            rect: Rect::new(0.0, y, w, content - y),
            title: Rect::new(46.0, y + 6.0, text_width, title_h),
            detail: (detail_h > 0.0).then(|| (detail, Rect::new(46.0, y + 6.0 + title_h, text_width, detail_h))),
        });
    }

    let form_area = match view.import {
        Some(_) => IMPORT_AREA,
        None if view.settings.is_some() => SETTINGS_AREA,
        None if view.tall_form => FORM_AREA + TALL,
        None => FORM_AREA,
    };
    let bottom = if view.form { form_area } else { ADD_AREA };
    l.list = Rect::new(0.0, top, w, content.min((h - top - bottom).max(0.0)));
    l.max_scroll = content - l.list.h;
    l.scroll = view.scroll.clamp(0.0, l.max_scroll);
    l.wanted_height = top + content.min(match view.import {
        Some(_) => 320.0,
        None if view.settings.is_some() => f32::MAX,
        None => 160.0,
    }) + bottom;

    let (list, offset) = (l.list, top - l.scroll);
    for row in &mut l.rows {
        row.rect.y += offset;
        row.title.y += offset;
        if let Some((_, detail)) = &mut row.detail {
            detail.y += offset;
        }
    }
    for step in &mut l.steps {
        step.rect.y += offset;
        step.check.y += offset;
    }
    for note in &mut l.notes {
        note.rect.y += offset;
    }
    for pick in &mut l.picks {
        for rect in [&mut pick.rect, &mut pick.title, &mut pick.label] {
            rect.y += offset;
        }
    }
    for rect in l.panel.iter_mut().map(|(r, _)| r).chain(l.labels.iter_mut().map(|t| &mut t.rect)) {
        rect.y += offset;
    }
    for (mut rect, hit) in targets {
        rect.y += offset;
        l.order.push((rect, hit));
        if let Some(rect) = rect.clip_y(list) {
            l.hits.push((rect, hit));
        }
    }

    let y = l.list.y + l.list.h;
    if view.form {
        let form = Rect::new(0.0, y, w, form_area);
        l.form = Some(form);
        l.fields = match view.import {
            Some(_) => vec![Rect::new(108.0, y + 8.0, w - 122.0, 28.0)],
            None if view.settings.is_some() => vec![],
            None => fields(form),
        };
        let buttons = y + form_area - if view.settings.is_some() { 38.0 } else { 42.0 };
        for (i, rect) in l.fields.clone().into_iter().enumerate() {
            l.push(rect, Hit::Field(i));
        }
        let save = if view.import.is_some() { 104.0 } else { 52.0 };
        l.push(Rect::new(w - save - 70.0, buttons, 52.0, BUTTON), Hit::Cancel);
        l.push(Rect::new(w - save - 14.0, buttons, save, BUTTON), Hit::Save);
    } else {
        l.push(Rect::new(10.0, y + 4.0, BUTTON, BUTTON), Hit::Add);
        l.push(Rect::new(w - 38.0, y + 4.0, BUTTON, BUTTON), Hit::Import);
    }
    l
}

const STEP_X: f32 = 70.0;
pub const STEP_OPEN: &str = "\u{A0}\u{25BE}";
pub const STEP_CLOSED: &str = "\u{A0}\u{25B8}";

fn progress(steps: &[steps::Step], open: bool) -> String {
    let count = format!("{}/{}", steps.iter().filter(|s| s.done).count(), steps.len());
    match steps.iter().find(|s| !s.done) {
        Some(next) if !open => format!("{count} · Tiếp: {}", next.title),
        _ => count,
    }
}

/// Drops words from the end until the text fits on one line.
fn one_line(text: String, height: &dyn Fn(&str) -> f32) -> String {
    let line = height("x");
    let mut short = text.as_str();
    let mut shown = text.clone();
    while height(&shown) > line {
        let Some((rest, _)) = short.rsplit_once(' ') else { break };
        short = rest;
        shown = format!("{short}…");
    }
    shown
}

fn notes(l: &mut Layout, targets: &mut Vec<(Rect, Hit)>, content: &mut f32, blocks: Vec<Block>, of: (u64, Option<usize>), measure: Measure) {
    let x = if of.1.is_some() { STEP_X } else { 46.0 };
    let width = l.list.w - x - 14.0;
    for (i, block) in blocks.into_iter().enumerate() {
        let (text, code) = match block {
            Block::Text(text) => (text, false),
            Block::Code(text) => (text, true),
        };
        let height = if code { measure(&text, Style::Code, width - CODE_PAD) + 12.0 } else { measure(&text, Style::Detail, width) };
        let rect = Rect::new(x, *content, width, height);
        if code {
            targets.push((Rect::new(x + width - 27.0, *content + 2.0, 25.0, 25.0), Hit::Copy(of.0, of.1, i)));
        }
        l.notes.push(NoteRow { rect, text, code });
        *content += height + 4.0;
    }
}

/// Room left of the text, and right of it for the copy icon
pub const CODE_PAD: f32 = 8.0 + 30.0;

/// Title, detail and date boxes.
fn fields(form: Rect) -> Vec<Rect> {
    let w = form.w - 28.0;
    vec![
        Rect::new(14.0, form.y + 8.0, w, 28.0),
        Rect::new(14.0, form.y + 56.0, w, form.h - 104.0),
        Rect::new(14.0, form.y + form.h - 42.0, w - 114.0, 28.0),
    ]
}

/// Lays out the settings panel and returns its height.
fn settings(l: &mut Layout, look: &Look, measure: Measure) -> f32 {
    let w = l.list.w;
    let value = 108.0;
    let mut y = 2.0;
    let label = |l: &mut Layout, x: f32, y: f32, text: &str, muted: bool| {
        l.labels.push(Label { rect: Rect::new(x, y, w - x - 8.0, 18.0), text: text.into(), muted, sample: None });
    };
    label(l, 14.0, y, "Mẫu màu", true);
    y += 22.0;
    let cell = (w - 28.0 - 18.0) / 4.0;
    for i in 0..THEMES.len() {
        let rect = Rect::new(14.0 + (cell + 6.0) * (i % 4) as f32, y + 44.0 * (i / 4) as f32, cell, 38.0);
        l.panel.push((rect, Hit::Theme(i)));
    }
    y += 44.0 * THEMES.len().div_ceil(4) as f32 + 4.0;
    label(l, 14.0, y, "Tự chọn màu", true);
    y += 22.0;
    let c = look.colors;
    for (i, (name, color)) in [("Giấy", c.paper), ("Chữ", c.text), ("Màu nhấn", c.accent)].into_iter().enumerate() {
        label(l, 14.0, y + 5.0, name, false);
        l.panel.push((Rect::new(value, y, 48.0, 28.0), Hit::Color(i)));
        label(l, value + 58.0, y + 5.0, &format!("#{color:06X}"), true);
        y += 32.0;
    }
    if let Some(text) = warning(c) {
        label(l, 14.0, y, &format!("⚠ {text}"), false);
        y += 22.0;
    }
    y += 4.0;
    let sizes = [TextSize::Small, TextSize::Medium, TextSize::Large].map(Hit::Size);
    for (name, width, hits) in [("Cỡ chữ", 54.0, &sizes[..]), ("Việc đã xong", 81.0, &[Hit::Hand(true), Hit::Hand(false)])] {
        label(l, 14.0, y + 5.0, name, false);
        for (i, hit) in hits.iter().enumerate() {
            l.panel.push((Rect::new(value + width * i as f32, y, width, 28.0), *hit));
        }
        y += 34.0;
    }
    label(l, 14.0, y + 5.0, "Độ đậm", false);
    l.panel.push((Rect::new(value, y, w - value - 58.0, 28.0), Hit::Opacity));
    label(l, w - 50.0, y + 5.0, &format!("{}%", look.opacity), true);
    y += 36.0;
    for (text, style) in [("Xem trước: việc đang làm", Style::Title), ("Xem trước: việc đã xong", Style::DoneTitle)] {
        let rect = Rect::new(14.0, y, w - 28.0, measure(text, style, w - 28.0));
        y += rect.h + 2.0;
        l.labels.push(Label { rect, text: text.into(), muted: style == Style::DoneTitle, sample: Some(style) });
    }
    y + 4.0
}

/// Names and widths, marker included. The last one shows only when the month has such a day.
pub const LEGEND: [(&str, f32); 4] = [("Đã qua", 62.0), ("Hôm nay", 74.0), ("Đang xem", 82.0), ("Còn việc trễ", 98.0)];

pub fn is_late(data: &Data, today: Date, day: Date) -> bool {
    day < today && data.has_open(day)
}

/// Adds the month grid below the header and returns its height.
fn calendar(l: &mut Layout, data: &Data, view: &View, w: f32) -> f32 {
    let (year, month) = view.month;
    let y = HEADER + 4.0;
    l.push(Rect::new(w - 138.0, y, 66.0, BUTTON), Hit::Today);
    l.push(Rect::new(w - 68.0, y, BUTTON, BUTTON), Hit::PrevMonth);
    l.push(Rect::new(w - 38.0, y, BUTTON, BUTTON), Hit::NextMonth);

    let first = Date { y: year, m: month, d: 1 }.weekday();
    let cell = (w - 20.0) / 7.0;
    let grid_y = y + BUTTON + 18.0;
    let count = days_in_month(year, month);
    for d in 1..=count {
        let i = first + d - 1;
        let rect = Rect::new(10.0 + cell * (i % 7) as f32, grid_y + (DAY_HEIGHT + 2.0) * (i / 7) as f32, cell, DAY_HEIGHT);
        l.push(rect, Hit::Day(Date { y: year, m: month, d }));
    }
    let weeks = (first + count).div_ceil(7) as f32;
    let mut height = grid_y - HEADER + weeks * (DAY_HEIGHT + 2.0) + 4.0;
    let late = (1..=count).any(|d| is_late(data, view.today, Date { y: year, m: month, d }));
    let mut x = 14.0;
    for (_, width) in LEGEND.iter().take(if late { 4 } else { 3 }) {
        if x + width > w - 6.0 {
            x = 14.0;
            height += 18.0;
        }
        l.legend.push(Rect::new(x, HEADER + height, *width, 16.0));
        x += width;
    }
    height += 24.0;
    l.calendar = Some(Rect::new(0.0, HEADER, w, height));
    height
}

/// Both arguments are x, y, width, height.
pub fn clamp_to_work_area(win: (i32, i32, i32, i32), work: (i32, i32, i32, i32)) -> (i32, i32) {
    let clamp = |pos: i32, len: i32, start: i32, room: i32| pos.min(start + room - len).max(start);
    (clamp(win.0, win.2, work.0, work.2), clamp(win.1, win.3, work.1, work.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    fn view(calendar: bool, scroll: f32) -> View {
        let today = d("2027-01-01");
        View { today, selected: today, month: (2027, 1), calendar, form: false, tall_form: false, scroll, hold: None, expanded: vec![], note: None, import: None, settings: None }
    }

    fn data(titles: &[String]) -> Data {
        let mut data = Data::default();
        for t in titles {
            data.upsert(None, t, "", d("2027-01-01"));
        }
        data
    }

    fn measure(text: &str, _: Style, _: f32) -> f32 {
        22.0 * text.chars().count().div_ceil(30) as f32
    }

    fn lay(data: &Data, view: &View) -> Layout {
        build(data, view, (320.0, 420.0), &measure)
    }

    fn days(l: &Layout) -> Vec<(Rect, Date)> {
        l.hits.iter().filter_map(|(r, h)| if let Hit::Day(d) = h { Some((*r, *d)) } else { None }).collect()
    }

    #[test]
    fn january_2027_starts_on_friday() {
        let days = days(&lay(&data(&[]), &view(true, 0.0)));
        assert_eq!(days.len(), 31);
        let (fri, sat, mon) = (days[0].0, days[1].0, days[3].0);
        assert_eq!(((fri.x - mon.x) / mon.w).round(), 4.0);
        assert_eq!(fri.y, sat.y);
        assert!(mon.y > fri.y);
        assert!(days.iter().all(|(r, _)| r.x >= 0.0 && r.x + r.w <= 320.0));
    }

    #[test]
    fn closed_calendar_has_no_day_hits() {
        assert!(days(&lay(&data(&[]), &view(false, 0.0))).is_empty());
    }

    #[test]
    fn long_list_scrolls_to_last() {
        let data = data(&vec!["x".to_string(); 50]);
        let max = lay(&data, &view(false, 0.0)).max_scroll;
        assert!(max > 0.0);
        let l = lay(&data, &view(false, max + 999.0));
        let last = l.rows.last().unwrap().rect;
        assert!((last.y + last.h - (l.list.y + l.list.h)).abs() < 0.1);
        assert!(l.hits.iter().any(|(r, h)| *h == Hit::Add && r.y + r.h <= 420.0));
    }

    #[test]
    fn rows_outside_list_are_not_clickable() {
        let data = data(&vec!["x".to_string(); 50]);
        let l = lay(&data, &view(false, 100.0));
        for (r, h) in &l.hits {
            if matches!(h, Hit::Check(_) | Hit::Edit(_) | Hit::Delete(_)) {
                assert!(r.y >= l.list.y && r.y + r.h <= l.list.y + l.list.h);
            }
        }
        assert!(!matches!(l.hit(20.0, l.list.y - 2.0), Some(Hit::Check(_))));
        assert_eq!(l.order.iter().filter(|(_, h)| matches!(h, Hit::Check(_))).count(), 50);
    }

    #[test]
    fn long_title_grows_row() {
        let l = lay(&data(&["x".repeat(300), "y".into()]), &view(false, 0.0));
        assert!(l.rows[0].rect.h > l.rows[1].rect.h * 3.0);
        assert!(l.rows[0].title.x + l.rows[0].title.w < 320.0);
    }

    #[test]
    fn panels_ask_for_more_height() {
        let data = data(&vec!["x".to_string(); 5]);
        let mut v = view(true, 0.0);
        assert!(lay(&data, &v).wanted_height > 480.0);
        v.form = true;
        let l = lay(&data, &v);
        assert!(l.wanted_height > 600.0);
        assert!(l.form.is_some() && !l.order.iter().any(|(_, h)| *h == Hit::Add));
    }

    #[test]
    fn import_replaces_the_list() {
        let data = data(&["x".into()]);
        let mut v = view(false, 0.0);
        v.form = true;
        v.import = Some(Import::new("a.md", &"## x\n- [ ] y\n".repeat(30), &data));
        let l = lay(&data, &v);
        assert!(l.rows.is_empty() && l.picks.len() == 30 && l.max_scroll > 0.0);
        assert_eq!(l.order.iter().filter(|(_, h)| matches!(h, Hit::Field(_))).count(), 1);
        assert!(l.hits.iter().any(|(r, h)| *h == Hit::Save && r.y + r.h <= 420.0));
        assert!(!l.order.iter().any(|(_, h)| matches!(h, Hit::Add | Hit::Import)));
    }

    #[test]
    fn settings_replace_the_list() {
        let data = data(&["x".into()]);
        let mut v = view(false, 0.0);
        v.form = true;
        v.settings = Some(data.settings.look);
        let l = build(&data, &v, (280.0, 900.0), &measure);
        assert!(l.rows.is_empty() && l.fields.is_empty() && l.max_scroll == 0.0);
        assert_eq!(l.panel.len(), 8 + 3 + 3 + 2 + 1);
        assert!(l.panel.iter().all(|(r, h)| r.x + r.w <= 280.0 && l.hits.contains(&(*r, *h))));
        assert!(l.wanted_height < 600.0);
    }

    #[test]
    fn legend_mentions_late_days_only_when_there_are_some() {
        let mut data = data(&[]);
        let mut v = view(true, 0.0);
        (v.today, v.selected) = (d("2027-01-14"), d("2027-01-14"));
        data.upsert(None, "x", "", d("2027-01-20"));
        assert_eq!(lay(&data, &v).legend.len(), 3);
        data.upsert(None, "x", "", d("2027-01-05"));
        let l = lay(&data, &v);
        assert_eq!(l.legend.len(), 4);
        let c = l.calendar.unwrap();
        assert!(l.legend.iter().all(|r| r.x + r.w <= 320.0 && r.y + r.h <= c.y + c.h));
        data.tasks[1].done = true;
        assert_eq!(lay(&data, &v).legend.len(), 3);
    }

    #[test]
    fn folded_note_keeps_only_the_header() {
        let mut data = data(&["x".into()]);
        data.settings.folded = true;
        let l = lay(&data, &view(true, 0.0));
        assert_eq!(l.order.iter().map(|o| o.1).collect::<Vec<_>>(), [Hit::Calendar, Hit::Pin, Hit::Menu]);
        assert_eq!(l.wanted_height, HEADER);
    }

    #[test]
    fn progress_stays_on_one_line() {
        let mut data = Data::default();
        data.upsert(None, "t", &format!("- [ ] {}", "từ ".repeat(40)), d("2027-01-01"));
        let text = lay(&data, &view(false, 0.0)).rows[0].detail.clone().unwrap().0;
        assert!(text.starts_with("0/1 · Tiếp: từ") && text.ends_with('…') && text.chars().count() <= 30, "{text}");
    }

    #[test]
    fn steps_open_one_note_at_a_time() {
        let mut data = Data::default();
        data.upsert(None, "Dời VPS", "- [x] a\n- [ ] b\n  - chạy: `pm2 list all`\n- [ ] c\n  ghi chú", d("2027-01-01"));
        let mut v = view(false, 0.0);
        let l = lay(&data, &v);
        assert_eq!(l.rows[0].detail.as_ref().unwrap().0, "1/3 · Tiếp: b");
        assert!(l.steps.is_empty() && l.hits.iter().any(|(_, h)| *h == Hit::Expand(1)));

        v.expanded = vec![1];
        v.note = Some((1, 1));
        let l = lay(&data, &v);
        assert_eq!(l.rows[0].detail.as_ref().unwrap().0, "1/3");
        assert_eq!(l.steps.iter().map(|s| (s.done, s.note)).collect::<Vec<_>>(), [(true, None), (false, Some(true)), (false, Some(false))]);
        assert_eq!(l.notes.iter().map(|n| (n.text.as_str(), n.code)).collect::<Vec<_>>(), [("chạy:", false), ("pm2 list all", true)]);
        assert!(l.hits.iter().any(|(_, h)| *h == Hit::Copy(1, Some(1), 1)));
        let bottoms: Vec<_> = l.steps.iter().map(|s| s.rect.y).collect();
        assert!(l.notes[1].rect.y + l.notes[1].rect.h <= bottoms[2]);
    }

    #[test]
    fn offscreen_window_comes_back() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(clamp_to_work_area((3000, 100, 320, 420), work), (1600, 100));
        assert_eq!(clamp_to_work_area((-500, 900, 320, 420), work), (0, 620));
        assert_eq!(clamp_to_work_area((50, 50, 320, 2000), work), (50, 0));
    }
}
