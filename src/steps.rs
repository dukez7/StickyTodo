//! Steps written as Markdown checkboxes inside a task's detail text.

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(String),
    Code(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Line of the checkbox in the detail text
    pub line: usize,
    pub title: String,
    pub done: bool,
    pub note: Vec<Block>,
}

/// Returns what comes before the first step, then the steps.
pub fn parse(detail: &str) -> (Vec<Block>, Vec<Step>) {
    let mut intro = vec![];
    let mut steps: Vec<Step> = vec![];
    let mut lines = detail.lines().enumerate();
    while let Some((line, raw)) = lines.next() {
        let text = raw.trim();
        if let Some((done, title)) = checkbox(text) {
            steps.push(Step { line, title: plain(title), done, note: vec![] });
            continue;
        }
        let note = steps.last_mut().map_or(&mut intro, |s| &mut s.note);
        if text.starts_with("```") {
            let indent = raw.len() - raw.trim_start().len();
            let body = lines.by_ref().map(|(_, l)| l).take_while(|l| l.trim() != "```");
            let body: Vec<_> = body.map(|l| l.get(indent..).filter(|_| l[..indent].trim().is_empty()).unwrap_or(l.trim_start())).collect();
            note.push(Block::Code(body.join("\n")));
        } else if !text.is_empty() {
            push_line(note, text.strip_prefix("- ").unwrap_or(text));
        }
    }
    (intro, steps)
}

pub fn toggle(detail: &str, line: usize) -> String {
    let flip = |(i, text): (usize, &str)| {
        let trimmed = text.trim_start();
        match checkbox(trimmed) {
            Some((done, title)) if i == line => {
                let indent = &text[..text.len() - trimmed.len()];
                format!("{indent}- [{}] {title}", if done { ' ' } else { 'x' })
            }
            _ => text.to_string(),
        }
    };
    detail.split('\n').enumerate().map(flip).collect::<Vec<_>>().join("\n")
}

fn checkbox(text: &str) -> Option<(bool, &str)> {
    let open = text.strip_prefix("- [ ] ").map(|t| (false, t));
    open.or_else(|| text.strip_prefix("- [x] ").or_else(|| text.strip_prefix("- [X] ")).map(|t| (true, t)))
}

/// A command in backticks that ends a line becomes its own block, so it can be copied.
fn push_line(note: &mut Vec<Block>, text: &str) {
    let command = text.strip_suffix('`').and_then(|t| t.split_once('`')).filter(|(_, c)| c.contains(' ') && !c.contains('`'));
    let (label, command) = command.map_or((text, None), |(label, c)| (label.trim_end(), Some(c)));
    let label = plain(label);
    if !label.is_empty() {
        match note.last_mut() {
            Some(Block::Text(previous)) => {
                previous.push('\n');
                previous.push_str(&label);
            }
            _ => note.push(Block::Text(label)),
        }
    }
    note.extend(command.map(|c| Block::Code(c.into())));
}

pub fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVE: &str = "**Không để 2 bot chạy cùng lúc**\n\n\
- [ ] [CŨ] Tắt hẳn bot. Dùng `delete`\n\n\
```bash\npm2 delete DukeTheBot\n- [ ] not a step\n```\n\n\
- [x] [PC] Chuyển sang máy mới\n  - Về PC: `scp root@old:/a.tgz E:\\a.tgz`\n  - Rồi **đẩy** lên\n\
- [ ] `/conan status`";

    fn text(s: &str) -> Block {
        Block::Text(s.into())
    }

    fn code(s: &str) -> Block {
        Block::Code(s.into())
    }

    #[test]
    fn reads_steps_and_notes() {
        let (intro, steps) = parse(MOVE);
        assert_eq!(intro, [text("Không để 2 bot chạy cùng lúc")]);
        let titles: Vec<_> = steps.iter().map(|s| (s.title.as_str(), s.done)).collect();
        assert_eq!(titles, [("[CŨ] Tắt hẳn bot. Dùng delete", false), ("[PC] Chuyển sang máy mới", true), ("/conan status", false)]);
        assert_eq!(steps[0].note, [code("pm2 delete DukeTheBot\n- [ ] not a step")]);
        assert_eq!(steps[1].note, [text("Về PC:"), code("scp root@old:/a.tgz E:\\a.tgz"), text("Rồi đẩy lên")]);
        assert!(steps[2].note.is_empty());
    }

    #[test]
    fn plain_detail_has_no_steps() {
        assert!(parse("Trước 16:00\n- gọi lại").1.is_empty());
    }

    #[test]
    fn indented_fences_lose_their_indent() {
        let (_, steps) = parse("- [ ] a\n  ```\n  x\n    y\n  ```");
        assert_eq!(steps[0].note, [code("x\n  y")]);
    }

    #[test]
    fn toggle_changes_one_line_only() {
        let steps = parse(MOVE).1;
        let once = toggle(MOVE, steps[0].line);
        assert!(parse(&once).1[0].done);
        assert_eq!(once.lines().zip(MOVE.lines()).filter(|(a, b)| a != b).count(), 1);
        assert_eq!(toggle(&once, steps[0].line), MOVE);
        assert_eq!(toggle(MOVE, 999), MOVE);
    }
}
