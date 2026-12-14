//! Time-zone bucketing. Events are stored in UTC ms; local day/hour are derived for the
//! user's chosen time zone and recomputed when it changes.

use chrono::{Datelike, NaiveDate, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

/// Days since 1970-01-01 of a local date.
pub fn day_number(d: NaiveDate) -> i64 {
    d.num_days_from_ce() as i64 - 719_163
}

pub fn date_from_day(day: i64) -> NaiveDate {
    NaiveDate::from_num_days_from_ce_opt((day + 719_163) as i32).unwrap_or_default()
}

#[derive(Debug, Clone, Copy)]
pub struct Bucketer {
    pub tz: Tz,
}

impl Bucketer {
    pub fn new(tz: Tz) -> Self {
        Self { tz }
    }

    /// Parse an IANA name, falling back to UTC.
    pub fn from_name(name: &str) -> Self {
        Self::new(name.parse().unwrap_or(chrono_tz::UTC))
    }

    /// The system time zone (IANA name) or UTC.
    pub fn system_tz_name() -> String {
        iana_time_zone_name().unwrap_or_else(|| "UTC".into())
    }

    /// (local day number, local hour 0-23, weekday 0=Mon..6=Sun)
    pub fn bucket(&self, ts_ms: i64) -> (i64, i64, i64) {
        let dt = match Utc.timestamp_millis_opt(ts_ms).single() {
            Some(d) => d.with_timezone(&self.tz),
            None => return (0, 0, 0),
        };
        let d = dt.date_naive();
        (
            day_number(d),
            dt.hour() as i64,
            d.weekday().num_days_from_monday() as i64,
        )
    }

    /// UTC ms of local midnight starting `day`.
    pub fn day_start_ms(&self, day: i64) -> i64 {
        let d = date_from_day(day);
        let naive = d.and_hms_opt(0, 0, 0).unwrap();
        self.tz
            .from_local_datetime(&naive)
            .earliest()
            .map(|t| t.timestamp_millis())
            .unwrap_or_else(|| naive.and_utc().timestamp_millis())
    }

    pub fn today(&self, now_ms: i64) -> i64 {
        self.bucket(now_ms).0
    }
}

fn iana_time_zone_name() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        if tz.parse::<Tz>().is_ok() {
            return Some(tz);
        }
    }
    #[cfg(unix)]
    {
        if let Ok(target) = std::fs::read_link("/etc/localtime") {
            let s = target.to_string_lossy().to_string();
            if let Some(idx) = s.find("zoneinfo/") {
                let name = &s[idx + 9..];
                if name.parse::<Tz>().is_ok() {
                    return Some(name.to_string());
                }
            }
        }
        if let Ok(s) = std::fs::read_to_string("/etc/timezone") {
            let name = s.trim();
            if name.parse::<Tz>().is_ok() {
                return Some(name.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_utc_event_lands_on_next_local_day_east() {
        // 2025-01-10 23:30 UTC
        let ts = 1_736_551_800_000;
        let utc = Bucketer::from_name("UTC").bucket(ts);
        let berlin = Bucketer::from_name("Europe/Berlin").bucket(ts);
        let ny = Bucketer::from_name("America/New_York").bucket(ts);
        assert_eq!(date_from_day(utc.0).to_string(), "2025-01-10");
        assert_eq!(utc.1, 23);
        assert_eq!(date_from_day(berlin.0).to_string(), "2025-01-11");
        assert_eq!(berlin.1, 0);
        assert_eq!(date_from_day(ny.0).to_string(), "2025-01-10");
        assert_eq!(ny.1, 18);
        // Half-hour offsets work too.
        let kolkata = Bucketer::from_name("Asia/Kolkata").bucket(ts);
        assert_eq!(date_from_day(kolkata.0).to_string(), "2025-01-11");
        assert_eq!(kolkata.1, 5);
    }

    #[test]
    fn weekday_and_day_start() {
        let b = Bucketer::from_name("Europe/Berlin");
        let day = day_number(NaiveDate::from_ymd_opt(2025, 1, 13).unwrap()); // Monday
        let start = b.day_start_ms(day);
        assert_eq!(b.bucket(start), (day, 0, 0));
        assert_eq!(b.bucket(start - 1).0, day - 1);
    }
}
