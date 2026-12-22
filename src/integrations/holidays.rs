//! holiday-cn 节假日数据获取、后台刷新与磁盘缓存。

use cpui::{Date, Waker};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

const CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(30 * 60);
const TIMEOUT_SECS: u64 = 8;

const SOURCES: [&str; 3] = [
    "https://raw.githubusercontent.com/NateScarlet/holiday-cn/master/{year}.json",
    "https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json",
    "https://fastly.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Statutory day off.
    Off,
    /// Weekend adjusted into a working day.
    Work,
}

pub type Days = HashMap<String, Kind>;

pub struct Holidays(Arc<Mutex<Arc<Days>>>);

impl Holidays {
    pub fn start(waker: Waker) -> Self {
        let shared = Arc::new(Mutex::new(Arc::new(Days::new())));
        let state = Arc::clone(&shared);
        thread::spawn(move || {
            let mut published = Arc::new(Days::new());
            loop {
                let year = Date::today().year();
                let years = [year - 1, year, year + 1];
                let mut merged = Days::new();
                let mut pending = Vec::new();
                for year in years {
                    match read_cache(&cache_path(year)) {
                        Some((days, fresh)) => {
                            merged.extend(days);
                            if !fresh {
                                pending.push(year);
                            }
                        }
                        None => pending.push(year),
                    }
                }
                // 先用磁盘缓存立即渲染，过期数据在后台刷新。
                publish(&state, &mut published, merged.clone(), &waker);

                let mut failed = false;
                for year in pending {
                    match fetch_year(year) {
                        Ok((days, text)) => {
                            write_cache(&cache_path(year), &text);
                            merged.extend(days);
                        }
                        Err(_) => failed = true,
                    }
                }
                publish(&state, &mut published, merged, &waker);
                thread::sleep(if failed {
                    RETRY_INTERVAL
                } else {
                    CHECK_INTERVAL
                });
            }
        });
        Self(shared)
    }

    pub fn snapshot(&self) -> Arc<Days> {
        Arc::clone(&self.0.lock().unwrap())
    }
}

fn publish(state: &Arc<Mutex<Arc<Days>>>, published: &mut Arc<Days>, next: Days, waker: &Waker) {
    if **published == next {
        return;
    }
    *published = Arc::new(next);
    *state.lock().unwrap() = Arc::clone(published);
    waker.wake();
}

fn cache_path(year: i32) -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rbar")
        .join("holiday-cn")
        .join(format!("{year}.json"))
}

fn read_cache(path: &Path) -> Option<(Days, bool)> {
    let metadata = fs::metadata(path).ok()?;
    let text = fs::read_to_string(path).ok()?;
    let days = parse_year(&text).ok()?;
    let fresh = metadata.modified().ok().is_none_or(|modified| {
        SystemTime::now()
            .duration_since(modified)
            .map_or(true, |age| age < CACHE_TTL)
    });
    Some((days, fresh))
}

fn write_cache(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, text).is_ok() && fs::rename(&tmp, path).is_err() {
        let _ = fs::write(path, text);
        let _ = fs::remove_file(&tmp);
    }
}

#[derive(Deserialize)]
struct YearFile {
    days: Vec<RawDay>,
}

#[derive(Deserialize)]
struct RawDay {
    date: String,
    #[serde(rename = "isOffDay")]
    is_off_day: bool,
}

fn parse_year(text: &str) -> Result<Days, String> {
    let file: YearFile = serde_json::from_str(text).map_err(|err| err.to_string())?;
    if file.days.is_empty() {
        return Err("no days in holiday data".into());
    }
    let mut days = Days::new();
    for day in file.days {
        if day.date.len() != 10 {
            return Err(format!("invalid date: {}", day.date));
        }
        days.insert(
            day.date,
            if day.is_off_day {
                Kind::Off
            } else {
                Kind::Work
            },
        );
    }
    Ok(days)
}

fn fetch_year(year: i32) -> Result<(Days, String), String> {
    let config = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(TIMEOUT_SECS)))
        .http_status_as_error(false)
        .build();
    let agent: ureq::Agent = config.into();
    let mut error = String::from("no holiday source succeeded");
    for source in SOURCES {
        let url = source.replace("{year}", &year.to_string());
        let text = match agent.get(&url).call() {
            Ok(mut response) if response.status().as_u16() == 200 => {
                match response.body_mut().read_to_string() {
                    Ok(text) => text,
                    Err(err) => {
                        error = err.to_string();
                        continue;
                    }
                }
            }
            Ok(response) => {
                error = format!("HTTP {}", response.status().as_u16());
                continue;
            }
            Err(err) => {
                error = err.to_string();
                continue;
            }
        };
        match parse_year(&text) {
            Ok(days) => return Ok((days, text)),
            Err(err) => error = err,
        }
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "year": 2026,
        "days": [
            {"name": "元旦", "date": "2026-01-01", "isOffDay": true},
            {"name": "元旦", "date": "2026-01-04", "isOffDay": false},
            {"name": "春节", "date": "2026-02-17", "isOffDay": true}
        ]
    }"#;

    #[test]
    fn parses_off_days_and_adjusted_workdays() {
        let days = parse_year(SAMPLE).unwrap();
        assert_eq!(days.get("2026-01-01"), Some(&Kind::Off));
        assert_eq!(days.get("2026-01-04"), Some(&Kind::Work));
        assert_eq!(days.get("2026-02-17"), Some(&Kind::Off));
        assert_eq!(days.get("2026-02-18"), None);
    }

    #[test]
    fn rejects_empty_or_malformed_data() {
        assert!(parse_year("{}").is_err());
        assert!(parse_year(r#"{"days": []}"#).is_err());
        assert!(parse_year(r#"{"days": [{"date": "bad", "isOffDay": true}]}"#).is_err());
        assert!(parse_year("not json").is_err());
    }

    #[test]
    fn cache_round_trip_and_freshness() {
        let dir = std::env::temp_dir().join(format!("rbar-holiday-test-{}", std::process::id()));
        let path = dir.join("2026.json");
        let _ = fs::remove_file(&path);
        assert!(read_cache(&path).is_none());

        write_cache(&path, SAMPLE);
        let (days, fresh) = read_cache(&path).expect("cached data");
        assert!(fresh);
        assert_eq!(days.get("2026-01-04"), Some(&Kind::Work));

        let _ = fs::remove_dir_all(dir);
    }
}
