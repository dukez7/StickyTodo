use crate::date::Date;
use crate::look::{Look, THEMES};
use crate::steps;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use std::fs;

#[derive(Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    pub date: Date,
    #[serde(default)]
    pub done: bool,
}

/// Only read, from data files older than `Look`
#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Paper {
    Yellow,
    Light,
    Dark,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing)]
    paper: Option<Paper>,
    pub look: Look,
    pub pinned: bool,
    pub folded: bool,
    pub autostart: bool,
    /// Physical pixels
    pub pos: Option<(i32, i32)>,
    /// DIPs
    pub size: (f32, f32),
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { paper: None, look: Look::default(), pinned: false, folded: false, autostart: true, pos: None, size: (320.0, 420.0) }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub tasks: Vec<Task>,
    pub settings: Settings,
}

impl Data {
    pub fn load(path: &Path) -> io::Result<Data> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Data::default()),
            Err(e) => return Err(e),
        };
        if let Ok(mut data) = serde_json::from_slice::<Data>(&bytes) {
            if let Some(paper) = data.settings.paper.take() {
                data.settings.look.colors = THEMES[paper as usize].1;
            }
            return Ok(data);
        }
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        fs::rename(path, path.with_file_name(format!("data.bad-{secs}.json")))?;
        Ok(Data::default())
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(tmp, path)
    }

    /// Open tasks first, then done ones, each in insertion order.
    /// `hold` keeps a just-toggled task in its old group.
    pub fn for_day(&self, day: Date, hold: Option<u64>) -> Vec<&Task> {
        let mut tasks: Vec<_> = self.tasks.iter().filter(|t| t.date == day).collect();
        tasks.sort_by_key(|t| t.done != (Some(t.id) == hold));
        tasks
    }

    /// Returns false, changing nothing, when the title is blank.
    pub fn upsert(&mut self, id: Option<u64>, title: &str, detail: &str, date: Date) -> bool {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return false;
        }
        let detail = detail.trim().replace("\r\n", "\n");
        match self.tasks.iter_mut().find(|t| Some(t.id) == id) {
            Some(task) => {
                task.title = title;
                task.detail = detail;
                task.date = date;
            }
            None => {
                let id = self.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1;
                self.tasks.push(Task { id, title, detail, date, done: false });
            }
        }
        true
    }

    /// Adds a task from a file; it is done when all its steps are.
    pub fn import(&mut self, title: &str, detail: &str, date: Date) {
        if self.upsert(None, title, detail, date) && let Some(task) = self.tasks.last_mut() {
            task.done = steps::parse(&task.detail).1.iter().all(|s| s.done);
        }
    }

    pub fn toggle(&mut self, id: u64) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
            task.done = !task.done;
        }
    }

    /// The task follows its steps: done once all are, open again when one is not.
    pub fn toggle_step(&mut self, id: u64, line: usize) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
            task.detail = steps::toggle(&task.detail, line);
            task.done = steps::parse(&task.detail).1.iter().all(|s| s.done);
        }
    }

    pub fn clear_done(&mut self, day: Date) {
        self.tasks.retain(|t| !(t.done && t.date == day));
    }

    pub fn has_open(&self, day: Date) -> bool {
        self.tasks.iter().any(|t| t.date == day && !t.done)
    }

    pub fn count_label(&self, day: Date) -> String {
        match self.tasks.iter().filter(|t| t.date == day && !t.done).count() {
            0 if self.tasks.iter().any(|t| t.date == day) => "Xong hết rồi".into(),
            0 => "Chưa có việc nào".into(),
            n => format!("Còn {n} việc"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("stickytodo-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn missing_file_gives_defaults() {
        let data = Data::load(&dir("missing").join("data.json")).unwrap();
        assert!(data.tasks.is_empty());
        assert_eq!(data.settings.look, Look::default());
        assert!(data.settings.autostart);
        assert_eq!(data.settings.size, (320.0, 420.0));
    }

    #[test]
    fn old_paper_becomes_a_theme() {
        let path = dir("paper").join("data.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, r#"{"tasks":[],"settings":{"paper":"Dark","pinned":true}}"#).unwrap();
        let mut data = Data::load(&path).unwrap();
        assert_eq!((data.settings.look.colors, data.settings.pinned), (THEMES[2].1, true));
        data.settings.look.colors = THEMES[5].1;
        data.settings.look.opacity = 80;
        data.save(&path).unwrap();
        assert_eq!(Data::load(&path).unwrap().settings.look, data.settings.look);
    }

    #[test]
    fn round_trip() {
        let path = dir("round").join("data.json");
        let mut data = Data::default();
        assert!(data.upsert(None, "Gọi lại cho ngân hàng", "Trước 16:00", d("2027-01-06")));
        data.tasks[0].done = true;
        data.save(&path).unwrap();
        data.save(&path).unwrap();
        let task = &Data::load(&path).unwrap().tasks[0];
        assert_eq!((task.title.as_str(), task.detail.as_str()), ("Gọi lại cho ngân hàng", "Trước 16:00"));
        assert_eq!((task.date, task.done), (d("2027-01-06"), true));
    }

    #[test]
    fn import_keeps_ticked_steps() {
        let mut data = Data::default();
        data.import("a", "- [x] 1\n- [ ] 2", d("2027-01-06"));
        data.import("b", "- [x] 1", d("2027-01-06"));
        assert_eq!(data.tasks.iter().map(|t| t.done).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn corrupt_file_is_kept() {
        let dir = dir("corrupt");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("data.json"), "{oops").unwrap();
        assert!(Data::load(&dir.join("data.json")).unwrap().tasks.is_empty());
        let kept = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).next().unwrap();
        assert!(kept.file_name().unwrap().to_str().unwrap().starts_with("data.bad-"));
        assert_eq!(fs::read_to_string(kept).unwrap(), "{oops");
    }

    #[test]
    fn for_day_filters_and_puts_done_last() {
        let mut data = Data::default();
        let today = d("2027-01-06");
        for (t, day) in [("a", today), ("b", today), ("late", d("2027-01-05"))] {
            data.upsert(None, t, "", day);
        }
        data.tasks[0].done = true;
        let titles: Vec<_> = data.for_day(today, None).iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["b", "a"]);
        let held: Vec<_> = data.for_day(today, Some(1)).iter().map(|t| t.title.as_str()).collect();
        assert_eq!(held, ["a", "b"]);
    }

    #[test]
    fn upsert_normalizes_and_edits() {
        let mut data = Data::default();
        let day = d("2027-01-06");
        assert!(data.upsert(None, "  a\r\nb ", " x\r\ny ", day));
        assert_eq!((data.tasks[0].title.as_str(), data.tasks[0].detail.as_str()), ("a b", "x\ny"));
        assert!(!data.upsert(None, "  \n", "", day));
        assert!(data.upsert(Some(data.tasks[0].id), "c", "", d("2027-01-07")));
        assert_eq!(data.tasks.len(), 1);
        assert_eq!((data.tasks[0].title.as_str(), data.tasks[0].date), ("c", d("2027-01-07")));
    }

    #[test]
    fn clear_done_keeps_other_days() {
        let mut data = Data::default();
        data.upsert(None, "a", "", d("2027-01-05"));
        data.upsert(None, "b", "", d("2027-01-06"));
        data.upsert(None, "c", "", d("2027-01-06"));
        data.tasks[0].done = true;
        data.tasks[1].done = true;
        data.clear_done(d("2027-01-06"));
        let titles: Vec<_> = data.tasks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["a", "c"]);
    }

    #[test]
    fn open_tasks_and_labels() {
        let mut data = Data::default();
        let day = d("2027-01-06");
        assert_eq!(data.count_label(day), "Chưa có việc nào");
        data.upsert(None, "Dời host cho bot", "", day);
        assert!(data.has_open(day));
        assert!(!data.has_open(d("2027-01-05")) && !data.has_open(d("2027-01-07")));
        assert_eq!(data.count_label(day), "Còn 1 việc");
        data.tasks[0].done = true;
        assert!(!data.has_open(day));
        assert_eq!(data.count_label(day), "Xong hết rồi");
    }

    #[test]
    fn steps_finish_and_reopen_the_task() {
        let mut data = Data::default();
        data.upsert(None, "Dời VPS", "- [ ] a\n- [ ] b", d("2027-01-06"));
        data.toggle_step(1, 0);
        assert!(!data.tasks[0].done);
        data.toggle_step(1, 1);
        assert!(data.tasks[0].done);
        data.toggle_step(1, 0);
        assert!(!data.tasks[0].done);
        data.toggle(1);
        assert_eq!((data.tasks[0].done, data.tasks[0].detail.as_str()), (true, "- [ ] a\n- [x] b"));
    }
}
