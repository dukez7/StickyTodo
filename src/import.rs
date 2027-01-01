//! Turns a Markdown file into tasks the user can pick from.

use crate::steps;
use crate::store::Data;

pub struct Pick {
    pub title: String,
    pub detail: String,
    pub label: String,
    pub on: bool,
}

pub struct Import {
    pub file: String,
    pub picks: Vec<Pick>,
}

impl Import {
    /// Sections whose title is already in the list start unticked.
    pub fn new(file: &str, text: &str, data: &Data) -> Import {
        let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
        let picks = sections(text, name).into_iter().map(|(title, detail)| {
            let known = data.tasks.iter().any(|t| t.title == title);
            let label = format!("{} bước{}", steps::parse(&detail).1.len(), if known { " · đã có trong app" } else { "" });
            Pick { title, detail, label, on: !known }
        });
        Import { file: file.into(), picks: picks.collect() }
    }

    pub fn chosen(&self) -> usize {
        self.picks.iter().filter(|p| p.on).count()
    }
}

/// Title and body of each `##` section that has steps. Steps above the first one go under the `#` title or the file name.
fn sections(text: &str, name: &str) -> Vec<(String, String)> {
    let mut found = vec![(name.to_string(), String::new())];
    let mut fenced = false;
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let trimmed = line.trim();
        let fence = if fenced { trimmed == "```" } else { trimmed.starts_with("```") };
        fenced ^= fence;
        let heading = |mark| line.strip_prefix(mark).filter(|_| !fenced && !fence).map(title).filter(|t| !t.is_empty());
        if let Some(title) = heading("## ") {
            found.push((title, String::new()));
        } else if let Some(title) = heading("# ").filter(|_| found.len() == 1) {
            found[0].0 = title;
        } else {
            let body = &mut found.last_mut().unwrap().1;
            body.push_str(line);
            body.push('\n');
        }
    }
    found.retain(|(_, body)| !steps::parse(body).1.is_empty());
    found
}

fn title(text: &str) -> String {
    steps::plain(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::Date;

    const PLAN: &str = "\u{FEFF}# Dời VPS\r\n\r\nGiới thiệu\r\n\r\n## A. **Trước**  ngày 6/1\r\n\r\n- [ ] Backup\r\n  - ghi chú\r\n\r\n\
```bash\r\n## not a heading\r\npm2 list\r\n```\r\n\r\n## Ghi chú\r\nkhông có bước\r\n\r\n## B. Kiểm tra\r\nlời dẫn\r\n- [x] một\r\n- [ ] hai\r\n";

    #[test]
    fn sections_with_steps_become_tasks() {
        let found = sections(PLAN, "file");
        assert_eq!(found.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["A. Trước ngày 6/1", "B. Kiểm tra"]);
        let note = &steps::parse(&found[0].1).1[0].note;
        assert_eq!(note[1], steps::Block::Code("## not a heading\npm2 list".into()));
        assert_eq!(steps::parse(&found[1].1).1.iter().map(|s| s.done).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn file_without_sections_is_one_task() {
        assert_eq!(sections("# Đi chợ\n- [ ] trứng", "file")[0].0, "Đi chợ");
        assert_eq!(sections("- [ ] trứng", "file")[0].0, "file");
        assert!(sections("# Đi chợ\ntrứng", "file").is_empty());
    }

    #[test]
    fn known_titles_start_unticked() {
        let mut data = Data::default();
        data.upsert(None, "A. Trước ngày 6/1", "", Date::parse("2027-01-01").unwrap());
        let import = Import::new("plan.v2.md", PLAN, &data);
        assert_eq!(import.picks.iter().map(|p| (p.label.as_str(), p.on)).collect::<Vec<_>>(), [("1 bước · đã có trong app", false), ("2 bước", true)]);
        assert_eq!(import.chosen(), 1);
    }
}
