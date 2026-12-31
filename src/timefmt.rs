use std::sync::OnceLock;

use chrono::{DateTime, Local, NaiveDateTime, Utc};
use chrono_tz::Tz;

/// The zone of the second clock and of the light rules that use local days and hours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    Named(Tz),
    /// The Mac's zone when its IANA name can't be found. Shows an offset, not a name.
    Local,
}

impl Zone {
    /// The configured IANA name, else the Mac's own zone.
    ///
    /// # Errors
    ///
    /// Returns a message when `name` is not a known IANA zone.
    pub fn from_config(name: Option<&str>) -> Result<Zone, String> {
        match name {
            Some(n) => n
                .parse::<Tz>()
                .map(Zone::Named)
                .map_err(|_| format!("unknown time zone {n:?} in timezone")),
            None => Ok(Zone::system()),
        }
    }

    /// $TZ, else the /etc/localtime link (".../zoneinfo/Europe/London"), else chrono's Local.
    pub fn system() -> Zone {
        let from_env = std::env::var("TZ")
            .ok()
            .and_then(|t| t.trim_start_matches(':').parse::<Tz>().ok());
        let from_link = || {
            let link = std::fs::read_link("/etc/localtime").ok()?;
            let s = link.to_string_lossy();
            let i = s.find("zoneinfo/")? + "zoneinfo/".len();
            s[i..].parse::<Tz>().ok()
        };
        from_env.or_else(from_link).map_or(Zone::Local, Zone::Named)
    }

    #[must_use]
    pub fn naive(self, t: DateTime<Utc>) -> NaiveDateTime {
        match self {
            Zone::Named(tz) => t.with_timezone(&tz).naive_local(),
            Zone::Local => t.with_timezone(&Local).naive_local(),
        }
    }

    fn abbrev(self, t: DateTime<Utc>) -> String {
        match self {
            Zone::Named(tz) => t.with_timezone(&tz).format("%Z").to_string(),
            Zone::Local => t.with_timezone(&Local).format("%:z").to_string(),
        }
    }

    /// "Europe/London", or "local time" when the name is unknown.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Zone::Named(tz) => tz.name().to_string(),
            Zone::Local => "local time".to_string(),
        }
    }
}

static ZONE: OnceLock<Zone> = OnceLock::new();

/// Sets the zone once at start. Later calls change nothing.
pub fn set_zone(z: Zone) {
    let _ = ZONE.set(z);
}

pub fn zone() -> Zone {
    *ZONE.get_or_init(Zone::system)
}

/// "08:07Z (08:07 GMT)", with the local date in front when it isn't today.
#[must_use]
pub fn both(t: DateTime<Utc>, now: DateTime<Utc>) -> String {
    both_in(t, now, zone())
}

#[must_use]
pub fn both_in(t: DateTime<Utc>, now: DateTime<Utc>, z: Zone) -> String {
    let local = z.naive(t);
    let today = z.naive(now).date();
    let day = if local.date() == today {
        String::new()
    } else {
        format!("{} ", local.format("%-d %b"))
    };
    format!(
        "{}{}Z ({} {})",
        day,
        t.format("%H:%M"),
        local.format("%H:%M"),
        z.abbrev(t)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::parse_ts;

    fn london() -> Zone {
        Zone::from_config(Some("Europe/London")).unwrap()
    }

    #[test]
    fn same_day_winter() {
        let now = parse_ts("2026-12-31T10:00:00Z").unwrap();
        let t = parse_ts("2026-12-31T08:07:37Z").unwrap();
        assert_eq!(both_in(t, now, london()), "08:07Z (08:07 GMT)");
    }

    #[test]
    fn other_day_summer() {
        let now = parse_ts("2026-07-03T10:00:00Z").unwrap();
        let t = parse_ts("2026-07-01T22:30:00Z").unwrap();
        assert_eq!(both_in(t, now, london()), "1 Jul 22:30Z (23:30 BST)");
    }

    #[test]
    fn other_zone() {
        let z = Zone::from_config(Some("America/New_York")).unwrap();
        let now = parse_ts("2026-12-31T10:00:00Z").unwrap();
        assert_eq!(both_in(now, now, z), "10:00Z (05:00 EST)");
        assert_eq!(z.name(), "America/New_York");
    }

    #[test]
    fn bad_zone_is_an_error() {
        assert!(Zone::from_config(Some("Mars/Olympus")).is_err());
    }

    #[test]
    fn local_fallback_shows_an_offset() {
        let now = parse_ts("2026-12-31T10:00:00Z").unwrap();
        let s = both_in(now, now, Zone::Local);
        assert!(s.starts_with("10:00Z ("), "{s}");
        assert!(s.contains(':'));
    }
}
