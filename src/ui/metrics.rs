//! CPU / RAM 采样与趋势图绘制。

use crate::platform::appbar::HEIGHT_DIP;
use cpui::{Color, FillRule, Font, FontWeight, LineJoin, Painter, Path, Sizing, StrokeStyle, Ui};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

const INTERVAL: Duration = Duration::from_millis(500);
const HISTORY: usize = 60;
// 底部边线占 1 个逻辑像素，卡片在剩余空间中上下各留 3 个像素。
const CARD_HEIGHT: i32 = HEIGHT_DIP - 1 - 2 * 3;
const CYAN: Color = Color::hex(0x4cd9fa);
const PURPLE: Color = Color::hex(0xab96ff);

struct CpuTimes {
    idle: u64,
    total: u64,
}

impl CpuTimes {
    fn read() -> Option<Self> {
        fn ticks(time: FILETIME) -> u64 {
            (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
        }
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        // GetSystemTimes 返回的内核时间已经包含空闲时间。
        Some(Self {
            idle: ticks(idle),
            total: ticks(kernel) + ticks(user),
        })
    }

    fn usage_since(&self, previous: &Self) -> Option<f32> {
        let elapsed = self.total.checked_sub(previous.total)?;
        let idle = self.idle.checked_sub(previous.idle)?;
        if elapsed == 0 {
            return None;
        }
        Some(100. * elapsed.saturating_sub(idle) as f32 / elapsed as f32)
    }
}

fn memory_usage() -> Option<f32> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.dwMemoryLoad.min(100) as f32)
}

#[derive(Default)]
pub struct Metrics {
    last: Option<Instant>,
    previous: Option<CpuTimes>,
    cpu: History,
    memory: History,
}

impl Metrics {
    pub fn draw(&mut self, ui: &mut Ui<'_>) {
        let now = Instant::now();
        let elapsed = self.last.map_or(INTERVAL, |last| now.duration_since(last));
        if elapsed >= INTERVAL {
            if elapsed > INTERVAL * 3 {
                // 唤醒后不把休眠前的数据连到当前曲线。
                *self = Self::default();
            }
            let times = CpuTimes::read();
            let usage = times
                .as_ref()
                .zip(self.previous.as_ref())
                .and_then(|(current, previous)| current.usage_since(previous));
            self.cpu.push(usage);
            self.memory.push(memory_usage());
            self.previous = times;
            self.last = Some(now);
        }
        ui.request_repaint_after(if elapsed >= INTERVAL {
            INTERVAL
        } else {
            INTERVAL - elapsed
        });
        self.cpu.card(ui, "CPU", CYAN);
        ui.row().w(5);
        self.memory.card(ui, "RAM", PURPLE);
    }
}

#[derive(Default)]
struct History(VecDeque<f32>);

impl History {
    fn push(&mut self, value: Option<f32>) {
        let Some(value) = value else {
            self.0.clear();
            return;
        };
        if self.0.len() == HISTORY {
            self.0.pop_front();
        }
        self.0.push_back(value);
    }

    fn card(&self, ui: &mut Ui<'_>, label: &str, color: Color) {
        let value = self
            .0
            .back()
            .map_or_else(|| "—".to_owned(), |v| format!("{v:.0}%"));
        ui.row()
            .size(74, CARD_HEIGHT)
            .rounded(5)
            .overflow_hidden()
            .bg(Color::hex(0x292929))
            .children(|ui| {
                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .pointer_events_none()
                    .aria_label(format_args!("{label} {value}"))
                    .paint(|p| {
                        let (w, h) = p.size();
                        if w <= 0. || h <= 0. {
                            return;
                        }
                        p.text(
                            Font::ui(11.).weight(FontWeight::SEMIBOLD),
                            (7., 2.),
                            label,
                            color,
                        );
                        let font = Font::mono(12.);
                        let x = (w - 7. - p.measure(font, &value)).round();
                        p.text(font, (x, 2.), &value, Color::hex(0xfafafa));
                        self.graph(p, color);
                    });
            });
    }

    fn graph(&self, p: &mut Painter<'_>, color: Color) {
        let Some(first) = self.0.front() else {
            return;
        };
        let (w, h) = p.size();
        let y = |value: f32| h - 1.5 - (h - 17.) * value / 100.;
        let mut path = Path::new();
        path.move_to(0., y(*first));
        if self.0.len() == 1 {
            path.line_to(w, y(*first));
        } else {
            let step = w / (self.0.len() - 1) as f32;
            for (i, value) in self.0.iter().enumerate().skip(1) {
                path.line_to(i as f32 * step, y(*value));
            }
        }
        p.stroke_path(&path, StrokeStyle::new(1.2).join(LineJoin::Round), color);
        path.line_to(w, h).line_to(0., h).close();
        p.fill_path(&path, FillRule::NonZero, color.alpha(0.28));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_uses_deltas_and_ignores_invalid_samples() {
        let start = CpuTimes {
            total: 1000,
            idle: 900,
        };
        let next = CpuTimes {
            total: 1200,
            idle: 1050,
        };
        assert_eq!(next.usage_since(&start), Some(25.));
        assert_eq!(start.usage_since(&start), None);
        assert_eq!(start.usage_since(&next), None);
    }

    #[test]
    fn history_evicts_oldest_and_clears_on_failure() {
        let mut history = History::default();
        for i in 0..=HISTORY {
            history.push(Some(i as f32));
        }
        assert_eq!(history.0.len(), HISTORY);
        assert_eq!(history.0.front(), Some(&1.));
        history.push(None);
        assert!(history.0.is_empty());
    }
}
