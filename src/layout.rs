use crate::date::{Date, days_in_month};
use crate::store::Data;

pub const HEADER: f32 = 52.0;
const ADD_AREA: f32 = 42.0;
const FORM_AREA: f32 = 150.0;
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
    Add,
    /// Native form control: 0 title, 1 detail, 2 date
    Field(usize),
    Cancel,
    Save,
}

pub struct View {
    pub today: Date,
    pub selected: Date,
    pub month: (i32, u32),
    pub calendar: bool,
    pub form: bool,
    pub scroll: f32,
    /// Task kept in its old place while its tick animation runs
    pub hold: Option<u64>,
}

pub struct Row {
    pub id: u64,
    pub rect: Rect,
    pub title: Rect,
    pub detail: Option<Rect>,
}

pub struct Layout {
    /// Visible targets only
    pub hits: Vec<(Rect, Hit)>,
    /// Every target in Tab order, including rows scrolled out of view
    pub order: Vec<Hit>,
    pub rows: Vec<Row>,
    pub list: Rect,
    pub calendar: Option<Rect>,
    pub form: Option<Rect>,
    pub scroll: f32,
    pub max_scroll: f32,
    pub wanted_height: f32,
}

impl Layout {
    fn push(&mut self, rect: Rect, hit: Hit) {
        self.hits.push((rect, hit));
        self.order.push(hit);
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h)
    }

    pub fn row_at(&self, x: f32, y: f32) -> Option<u64> {
        let row = self.rows.iter().find(|r| r.rect.contains(x, y));
        row.filter(|_| self.list.contains(x, y)).map(|r| r.id)
    }
}

pub fn build(data: &Data, view: &View, size: (f32, f32), measure: &dyn Fn(&str, bool, bool, f32) -> f32) -> Layout {
    let (w, h) = size;
    let mut l = Layout {
        hits: vec![],
        order: vec![],
        rows: vec![],
        list: Rect::new(0.0, HEADER, w, 0.0),
        calendar: None,
        form: None,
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
        top += calendar(&mut l, view, w);
    }
    top += 4.0;

    let text_width = w - 96.0;
    let mut content = 0.0;
    for task in data.for_day(view.selected, view.hold) {
        let title_h = measure(&task.title, task.done, false, text_width);
        let detail_h = if task.detail.is_empty() { 0.0 } else { measure(&task.detail, task.done, true, text_width) };
        let height = (title_h + detail_h + 12.0).max(DAY_HEIGHT);
        l.rows.push(Row {
            id: task.id,
            rect: Rect::new(0.0, content, w, height),
            title: Rect::new(46.0, content + 6.0, text_width, title_h),
            detail: (detail_h > 0.0).then(|| Rect::new(46.0, content + 6.0 + title_h, text_width, detail_h)),
        });
        content += height;
    }

    let bottom = if view.form { FORM_AREA } else { ADD_AREA };
    l.list = Rect::new(0.0, top, w, content.min((h - top - bottom).max(0.0)));
    l.max_scroll = content - l.list.h;
    l.scroll = view.scroll.clamp(0.0, l.max_scroll);
    l.wanted_height = top + content.min(160.0) + bottom;

    let (list, offset) = (l.list, top - l.scroll);
    for row in &mut l.rows {
        row.rect.y += offset;
        row.title.y += offset;
        if let Some(detail) = &mut row.detail {
            detail.y += offset;
        }
        let y = row.rect.y;
        let targets = [
            (Rect::new(8.0, y + 3.0, 30.0, 30.0), Hit::Check(row.id)),
            (Rect::new(42.0, y + 4.0, text_width + 8.0, row.rect.h - 8.0), Hit::Edit(row.id)),
            (Rect::new(w - 36.0, y + 4.0, BUTTON, BUTTON), Hit::Delete(row.id)),
        ];
        for (rect, hit) in targets {
            l.order.push(hit);
            if let Some(rect) = rect.clip_y(list) {
                l.hits.push((rect, hit));
            }
        }
    }

    let y = l.list.y + l.list.h;
    if view.form {
        l.form = Some(Rect::new(0.0, y, w, FORM_AREA));
        for (i, rect) in fields(l.form.unwrap()).into_iter().enumerate() {
            l.push(rect, Hit::Field(i));
        }
        l.push(Rect::new(w - 122.0, y + 108.0, 52.0, BUTTON), Hit::Cancel);
        l.push(Rect::new(w - 66.0, y + 108.0, 52.0, BUTTON), Hit::Save);
    } else {
        l.push(Rect::new(10.0, y + 4.0, 112.0, BUTTON), Hit::Add);
    }
    l
}

/// Title, detail and date boxes, borders included.
pub fn fields(form: Rect) -> [Rect; 3] {
    let w = form.w - 28.0;
    [
        Rect::new(14.0, form.y + 8.0, w, 28.0),
        Rect::new(14.0, form.y + 56.0, w, 46.0),
        Rect::new(14.0, form.y + 108.0, w - 114.0, 28.0),
    ]
}

/// Adds the month grid below the header and returns its height.
fn calendar(l: &mut Layout, view: &View, w: f32) -> f32 {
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
    let height = grid_y - HEADER + weeks * (DAY_HEIGHT + 2.0) + 6.0;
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
        View { today, selected: today, month: (2027, 1), calendar, form: false, scroll, hold: None }
    }

    fn data(titles: &[String]) -> Data {
        let mut data = Data::default();
        for t in titles {
            data.upsert(None, t, "", d("2027-01-01"));
        }
        data
    }

    fn measure(text: &str, _: bool, _: bool, _: f32) -> f32 {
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
        assert_eq!(l.order.iter().filter(|h| matches!(h, Hit::Check(_))).count(), 50);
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
        assert!(l.form.is_some() && !l.order.contains(&Hit::Add));
    }

    #[test]
    fn folded_note_keeps_only_the_header() {
        let mut data = data(&["x".into()]);
        data.settings.folded = true;
        let l = lay(&data, &view(true, 0.0));
        assert_eq!(l.order, [Hit::Calendar, Hit::Pin, Hit::Menu]);
        assert_eq!(l.wanted_height, HEADER);
    }

    #[test]
    fn offscreen_window_comes_back() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(clamp_to_work_area((3000, 100, 320, 420), work), (1600, 100));
        assert_eq!(clamp_to_work_area((-500, 900, 320, 420), work), (0, 620));
        assert_eq!(clamp_to_work_area((50, 50, 320, 2000), work), (50, 0));
    }
}
