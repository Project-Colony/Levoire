//! A date and time of this computer's clock, for people to read.

use rusqlite::{Connection, OptionalExtension};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment {
    /// As "2026-12-22".
    pub day: String,
    /// As "21:04".
    pub time: String,
    /// 0 is today and 1 yesterday. Negative when the clock was ahead.
    pub days_ago: i64,
}

impl Moment {
    /// SQLite knows the time zone, which the standard library does not.
    pub fn new(time: SystemTime) -> Option<Self> {
        let seconds = i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
        Connection::open_in_memory()
            .ok()?
            .query_row(
                "SELECT date(?1, 'unixepoch', 'localtime'), strftime('%H:%M', ?1, 'unixepoch', 'localtime'),
                    CAST(julianday('now', 'localtime', 'start of day')
                        - julianday(?1, 'unixepoch', 'localtime', 'start of day') AS INTEGER)",
                [seconds],
                |row| {
                    Ok(Self {
                        day: row.get(0)?,
                        time: row.get(1)?,
                        days_ago: row.get(2)?,
                    })
                },
            )
            .optional()
            .ok()?
    }

    pub fn now() -> Option<Self> {
        Self::new(SystemTime::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn days_are_those_of_the_calendar() {
        let now = Moment::now().unwrap();
        assert_eq!(now.days_ago, 0);
        assert_eq!((now.day.len(), now.time.len()), (10, 5));
        let day = Duration::from_secs(24 * 3_600);
        let ago = |days| Moment::new(SystemTime::now() - day * days).unwrap();
        // Two days of the year do not have 24 hours.
        assert!((29..=31).contains(&ago(30).days_ago));
        assert!(ago(400).day < now.day);
        assert_eq!(Moment::new(UNIX_EPOCH - day), None);
    }
}
