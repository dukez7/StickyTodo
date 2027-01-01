use serde::{Deserialize, Serialize};
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Date {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}

const WEEKDAYS: [&str; 7] = ["Thứ hai", "Thứ ba", "Thứ tư", "Thứ năm", "Thứ sáu", "Thứ bảy", "Chủ nhật"];

impl Date {
    pub fn parse(s: &str) -> Option<Date> {
        let mut parts = s.split('-');
        let date = Date {
            y: parts.next()?.parse().ok()?,
            m: parts.next()?.parse().ok()?,
            d: parts.next()?.parse().ok()?,
        };
        let valid = parts.next().is_none()
            && (1601..=9999).contains(&date.y)
            && (1..=12).contains(&date.m)
            && (1..=days_in_month(date.y, date.m)).contains(&date.d);
        valid.then_some(date)
    }

    pub fn today() -> Date {
        let t = unsafe { GetLocalTime() };
        Date { y: t.wYear.into(), m: t.wMonth.into(), d: t.wDay.into() }
    }

    /// 0 = Monday
    pub fn weekday(self) -> u32 {
        // Sakamoto's method, which counts from Sunday
        let offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if self.m < 3 { self.y - 1 } else { self.y };
        let sunday_based = y + y / 4 - y / 100 + y / 400 + offsets[self.m as usize - 1] + self.d as i32;
        ((sunday_based + 6) % 7) as u32
    }

    pub fn heading(self, today: Date) -> String {
        let name = WEEKDAYS[self.weekday() as usize];
        if self == today {
            format!("Hôm nay, {} {}/{}", name.to_lowercase(), self.d, self.m)
        } else {
            format!("{name} {}/{}", self.d, self.m)
        }
    }
}

/// Milliseconds until one second past the next local midnight.
pub fn ms_to_midnight() -> u32 {
    let t = unsafe { GetLocalTime() };
    let secs = (u32::from(t.wHour) * 60 + u32::from(t.wMinute)) * 60 + u32::from(t.wSecond);
    (86_401 - secs) * 1000
}

impl TryFrom<String> for Date {
    type Error = String;
    fn try_from(s: String) -> Result<Date, String> {
        Date::parse(&s).ok_or_else(|| format!("invalid date {s}"))
    }
}

impl From<Date> for String {
    fn from(d: Date) -> String {
        format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
    }
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn add_months(y: i32, m: u32, delta: i32) -> (i32, u32) {
    let months = y * 12 + m as i32 - 1 + delta;
    (months.div_euclid(12), months.rem_euclid(12) as u32 + 1)
}

pub fn rollover(selected: Date, old_today: Date, new_today: Date) -> Date {
    if selected == old_today { new_today } else { selected }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    #[test]
    fn calendar_math() {
        assert_eq!(d("2027-01-01").weekday(), 4);
        assert_eq!(d("2028-02-29").weekday(), 1);
        assert_eq!((days_in_month(2028, 2), days_in_month(2027, 2)), (29, 28));
        assert_eq!((add_months(2027, 1, -1), add_months(2027, 12, 1)), ((2026, 12), (2028, 1)));
    }

    #[test]
    fn rejects_invalid_dates() {
        for s in ["2027-02-30", "2027-13-01", "2027-00-10", "abc", "2027-01", "2027-01-01-01"] {
            assert!(Date::parse(s).is_none(), "{s}");
        }
    }

    #[test]
    fn headings() {
        let today = d("2027-01-01");
        assert_eq!(today.heading(today), "Hôm nay, thứ sáu 1/1");
        assert_eq!(d("2027-01-05").heading(today), "Thứ ba 5/1");
        assert_eq!(d("2027-01-03").heading(today), "Chủ nhật 3/1");
    }

    #[test]
    fn rollover_only_moves_when_viewing_today() {
        let (old, new) = (d("2027-01-01"), d("2027-01-02"));
        assert_eq!(rollover(old, old, new), new);
        assert_eq!(rollover(d("2027-01-05"), old, new), d("2027-01-05"));
    }
}
