//! CPU / RAM 采样、系统信息与趋势图数据。

use crate::platform::appbar::HEIGHT_DIP;
use crate::ui::popup::Anchor;
use cpui::{Color, FillRule, Font, FontWeight, LineJoin, Painter, Path, Sizing, StrokeStyle, Ui};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use windows::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessorPerformanceInformation,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME};
use windows::Win32::System::Power::{
    CallNtPowerInformation, PROCESSOR_POWER_INFORMATION, ProcessorInformation,
};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_DWORD, REG_EXPAND_SZ, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationProcessorCore, RelationProcessorPackage,
};
use windows::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetSystemTimes,
};
use windows::core::PCWSTR;

const INTERVAL: Duration = Duration::from_millis(500);
pub(crate) const HISTORY: usize = 120;
// 底部边线占 1 个逻辑像素，卡片在剩余空间中上下各留 3 个像素。
const CARD_HEIGHT: i32 = HEIGHT_DIP - 1 - 2 * 3;
const CARD_WIDTH: i32 = 74;
const CARD_GAP: i32 = 5;
const CYAN: Color = Color::hex(0x4cd9fa);
const PURPLE: Color = Color::hex(0xab96ff);
const CPU_REGISTRY_KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

#[derive(Clone, Copy, Debug, Default)]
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

/// NtQuerySystemInformation(SystemProcessorPerformanceInformation) 返回的单个逻辑处理器性能信息。
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPerformance {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    _dpc_time: i64,
    _interrupt_time: i64,
    _interrupt_count: u32,
}

impl ProcessorPerformance {
    fn times(&self) -> CpuTimes {
        let idle = self.idle_time.max(0) as u64;
        let kernel = self.kernel_time.max(0) as u64;
        let user = self.user_time.max(0) as u64;
        // 与 GetSystemTimes 一致，内核时间包含空闲时间。
        CpuTimes {
            idle,
            total: kernel.saturating_add(user),
        }
    }
}

fn read_core_times(count: usize) -> Option<Vec<CpuTimes>> {
    if count == 0 {
        return None;
    }
    let mut buffer = vec![ProcessorPerformance::default(); count];
    let mut returned = 0u32;
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            buffer.as_mut_ptr().cast(),
            (buffer.len() * size_of::<ProcessorPerformance>()) as u32,
            &mut returned,
        )
    };
    if status.0 < 0 {
        return None;
    }
    let entries = (returned as usize / size_of::<ProcessorPerformance>()).min(buffer.len());
    if entries == 0 {
        return None;
    }
    Some(
        buffer[..entries]
            .iter()
            .map(ProcessorPerformance::times)
            .collect(),
    )
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CpuInfo {
    pub name: String,
    pub base_mhz: u32,
    pub physical_cores: u32,
    pub logical_cores: u32,
    pub packages: u32,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn registry_string(subkey: &str, name: &str) -> Option<String> {
    let subkey = wide(subkey);
    let name = wide(name);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS
        || size == 0
        || size > 32 * 1024
        || !(kind == REG_SZ || kind == REG_EXPAND_SZ)
    {
        let _ = unsafe { RegCloseKey(key) };
        return None;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    let mut written = size;
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buffer.as_mut_ptr().cast::<u8>()),
            Some(&mut written),
        )
    };
    let _ = unsafe { RegCloseKey(key) };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = (written as usize / 2).min(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..len]);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn registry_u32(subkey: &str, name: &str) -> Option<u32> {
    let subkey = wide(subkey);
    let name = wide(name);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let mut kind = REG_VALUE_TYPE::default();
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some((&mut data as *mut u32).cast::<u8>()),
            Some(&mut size),
        )
    };
    let _ = unsafe { RegCloseKey(key) };
    if status != ERROR_SUCCESS || kind != REG_DWORD || size != size_of::<u32>() as u32 {
        return None;
    }
    Some(data)
}

fn count_processor_records(
    relationship: windows::Win32::System::SystemInformation::LOGICAL_PROCESSOR_RELATIONSHIP,
) -> Option<u32> {
    let mut len = 0u32;
    // 第一次调用返回 ERROR_INSUFFICIENT_BUFFER，同时给出所需字节数。
    let _ = unsafe { GetLogicalProcessorInformationEx(relationship, None, &mut len) };
    if len == 0 {
        return None;
    }
    let mut buffer = vec![0u8; len as usize];
    let mut returned = 0u32;
    unsafe {
        GetLogicalProcessorInformationEx(
            relationship,
            Some(buffer.as_mut_ptr().cast()),
            &mut returned,
        )
    }
    .ok()?;
    let len = (returned as usize).min(buffer.len());
    let bytes = &buffer[..len];
    let mut offset = 0usize;
    let mut count = 0u32;
    while offset + 8 <= bytes.len() {
        // SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX: Relationship (4 bytes), Size (4 bytes)。
        let size = u32::from_ne_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        if size < 8 || offset + size > bytes.len() {
            return None;
        }
        count += 1;
        offset += size;
    }
    (offset == bytes.len() && count > 0).then_some(count)
}

/// 个别受限环境里 GetLogicalProcessorInformationEx 的第二次调用也会失败，
/// 此时从 CPUID 推算每颗处理器的核心数与线程数。
#[cfg(target_arch = "x86_64")]
fn cpuid_topology(logical_cores: u32) -> Option<(u32, u32)> {
    use core::arch::x86_64::__cpuid_count;

    let logical_cores = logical_cores.max(1);
    let max_leaf = __cpuid_count(0, 0).eax;
    if max_leaf < 1 {
        return None;
    }
    let leaf1 = __cpuid_count(1, 0);
    let has_htt = leaf1.edx & (1 << 28) != 0;
    let mut smt_threads = if has_htt { 2 } else { 1 };
    let mut cores_per_package = 0u32;

    if max_leaf >= 0xB {
        let mut package_threads = 0u32;
        for subleaf in 0..8 {
            let leaf = __cpuid_count(0xB, subleaf);
            let kind = (leaf.ecx >> 8) & 0xff;
            if kind == 0 {
                break;
            }
            let count = leaf.ebx & 0xffff;
            if count == 0 {
                break;
            }
            if kind == 1 {
                smt_threads = count.max(1);
            } else if kind == 2 {
                package_threads = count;
            }
        }
        if package_threads > 0 {
            cores_per_package = (package_threads / smt_threads.max(1)).max(1);
        }
    }
    if cores_per_package == 0 && max_leaf >= 4 {
        for subleaf in 0..8 {
            let leaf = __cpuid_count(4, subleaf);
            if leaf.eax & 0x1f == 0 {
                break;
            }
            let cores = ((leaf.eax >> 26) & 0x3f) + 1;
            cores_per_package = cores_per_package.max(cores);
        }
    }
    if cores_per_package == 0 {
        cores_per_package = if has_htt {
            (logical_cores / 2).max(1)
        } else {
            logical_cores
        };
    }
    let threads_per_package = cores_per_package.saturating_mul(smt_threads.max(1));
    let packages = (logical_cores / threads_per_package.max(1)).max(1);
    let physical_cores = cores_per_package
        .saturating_mul(packages)
        .min(logical_cores)
        .max(1);
    Some((physical_cores, packages))
}

#[cfg(not(target_arch = "x86_64"))]
fn cpuid_topology(_logical_cores: u32) -> Option<(u32, u32)> {
    None
}

fn detect_topology(logical_cores: u32) -> (u32, u32) {
    let cores = count_processor_records(RelationProcessorCore).unwrap_or(0);
    let packages = count_processor_records(RelationProcessorPackage).unwrap_or(0);
    if cores > 0 {
        return (cores, packages.max(1));
    }
    cpuid_topology(logical_cores).unwrap_or((logical_cores.max(1), 1))
}

fn detect_logical_cores() -> u32 {
    let logical = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    if logical > 0 {
        return logical;
    }
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
}

impl CpuInfo {
    fn detect() -> Self {
        let name = registry_string(CPU_REGISTRY_KEY, "ProcessorNameString").unwrap_or_default();
        let base_mhz = registry_u32(CPU_REGISTRY_KEY, "~MHz").unwrap_or(0);
        let logical_cores = detect_logical_cores().max(1);
        let (cores, packages) = detect_topology(logical_cores);
        Self {
            name: name.trim().to_owned(),
            base_mhz,
            physical_cores: if cores > 0 { cores } else { logical_cores },
            logical_cores,
            packages: packages.max(1),
        }
    }
}

fn current_cpu_mhz(logical_cores: usize) -> Option<u32> {
    if logical_cores == 0 || logical_cores > 4096 {
        return None;
    }
    let mut buffer = vec![PROCESSOR_POWER_INFORMATION::default(); logical_cores];
    let bytes = (buffer.len() * size_of::<PROCESSOR_POWER_INFORMATION>()) as u32;
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(buffer.as_mut_ptr().cast()),
            bytes,
        )
    };
    if status.0 < 0 {
        return None;
    }
    let (sum, count) = buffer
        .iter()
        .filter(|processor| processor.CurrentMhz > 0)
        .fold((0u64, 0u64), |(sum, count), processor| {
            (sum + u64::from(processor.CurrentMhz), count + 1)
        });
    (count > 0).then(|| (sum / count) as u32)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemoryStats {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub usage_percent: f32,
    pub commit_used_bytes: u64,
    pub commit_limit_bytes: u64,
    pub cache_bytes: u64,
    pub paged_pool_bytes: u64,
    pub nonpaged_pool_bytes: u64,
    pub processes: u32,
    pub threads: u32,
    pub handles: u32,
}

impl MemoryStats {
    fn from_performance(perf: &PERFORMANCE_INFORMATION) -> Self {
        let page = perf.PageSize.max(1) as u64;
        let bytes = |pages: usize| (pages as u64).saturating_mul(page);
        let total = bytes(perf.PhysicalTotal);
        let available = bytes(perf.PhysicalAvailable).min(total);
        let used = total.saturating_sub(available);
        let usage_percent = if total > 0 {
            used as f32 / total as f32 * 100.
        } else {
            0.
        };
        Self {
            total_bytes: total,
            used_bytes: used,
            available_bytes: available,
            usage_percent,
            commit_used_bytes: bytes(perf.CommitTotal),
            commit_limit_bytes: bytes(perf.CommitLimit),
            cache_bytes: bytes(perf.SystemCache),
            paged_pool_bytes: bytes(perf.KernelPaged),
            nonpaged_pool_bytes: bytes(perf.KernelNonpaged),
            processes: perf.ProcessCount,
            threads: perf.ThreadCount,
            handles: perf.HandleCount,
        }
    }

    fn read() -> Option<Self> {
        let mut perf = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        unsafe { GetPerformanceInfo(&mut perf, perf.cb) }.ok()?;
        Some(Self::from_performance(&perf))
    }
}

/// 顶栏 CPU / RAM 卡片的悬停状态与定位锚点。
#[derive(Clone, Copy, Debug, Default)]
pub struct Hover {
    pub cpu_hovered: bool,
    pub cpu_anchor: Anchor,
    pub ram_hovered: bool,
    pub ram_anchor: Anchor,
}

#[derive(Default)]
pub struct Metrics {
    last: Option<Instant>,
    previous: Option<CpuTimes>,
    cpu: History,
    memory: History,
    previous_cores: Option<Vec<CpuTimes>>,
    core_history: Vec<History>,
    initialized: bool,
    info: CpuInfo,
    memory_stats: MemoryStats,
    speed_mhz: u32,
    uptime_secs: u64,
}

impl Metrics {
    /// 按采样间隔刷新数据，返回距离下一次采样建议的重绘间隔。
    pub fn refresh(&mut self) -> Duration {
        let now = Instant::now();
        let elapsed = self.last.map_or(INTERVAL, |last| now.duration_since(last));
        if elapsed < INTERVAL {
            return INTERVAL - elapsed;
        }
        if elapsed > INTERVAL * 3 {
            // 唤醒后不把休眠前的数据连到当前曲线。
            self.reset_samples();
        }
        self.ensure_info();
        self.sample();
        self.last = Some(now);
        INTERVAL
    }

    fn ensure_info(&mut self) {
        if self.initialized {
            return;
        }
        self.info = CpuInfo::detect();
        let logical = self.info.logical_cores.max(1) as usize;
        self.core_history = (0..logical).map(|_| History::default()).collect();
        self.initialized = true;
    }

    fn reset_samples(&mut self) {
        self.previous = None;
        self.previous_cores = None;
        self.cpu.clear();
        self.memory.clear();
        for history in &mut self.core_history {
            history.clear();
        }
        self.memory_stats = MemoryStats::default();
        self.speed_mhz = 0;
        self.uptime_secs = 0;
    }

    fn sample(&mut self) {
        let times = CpuTimes::read();
        let usage = times
            .as_ref()
            .zip(self.previous.as_ref())
            .and_then(|(current, previous)| current.usage_since(previous));
        self.cpu.push(usage);
        self.previous = times;

        let previous_cores = self.previous_cores.take();
        if let Some(current) = read_core_times(self.core_history.len()) {
            let usages: Vec<Option<f32>> = (0..self.core_history.len())
                .map(|index| {
                    current
                        .get(index)
                        .zip(
                            previous_cores
                                .as_ref()
                                .and_then(|previous| previous.get(index)),
                        )
                        .and_then(|(current, previous)| current.usage_since(previous))
                })
                .collect();
            for (history, usage) in self.core_history.iter_mut().zip(usages) {
                history.push(usage);
            }
            self.previous_cores = Some(current);
        } else {
            for history in &mut self.core_history {
                history.push(None);
            }
            self.previous_cores = None;
        }

        let memory = MemoryStats::read();
        self.memory
            .push(memory.as_ref().map(|stats| stats.usage_percent));
        if let Some(stats) = memory {
            self.memory_stats = stats;
        }
        self.speed_mhz =
            current_cpu_mhz(self.info.logical_cores as usize).unwrap_or(self.info.base_mhz);
        self.uptime_secs =
            unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    }

    pub fn draw(&mut self, ui: &mut Ui<'_>) -> Hover {
        let delay = self.refresh();
        ui.request_repaint_after(delay);
        let (cpu_hovered, cpu_anchor) = self.cpu.card(ui, "CPU", CYAN);
        ui.row().w(CARD_GAP);
        let (ram_hovered, ram_anchor) = self.memory.card(ui, "RAM", PURPLE);
        Hover {
            cpu_hovered,
            cpu_anchor,
            ram_hovered,
            ram_anchor,
        }
    }

    pub fn info(&self) -> &CpuInfo {
        &self.info
    }

    pub fn logical_cores(&self) -> usize {
        self.info.logical_cores.max(1) as usize
    }

    pub fn speed_mhz(&self) -> u32 {
        if self.speed_mhz > 0 {
            self.speed_mhz
        } else {
            self.info.base_mhz
        }
    }

    pub fn uptime_secs(&self) -> u64 {
        self.uptime_secs
    }

    pub fn memory_stats(&self) -> &MemoryStats {
        &self.memory_stats
    }

    pub fn cpu_history(&self) -> &VecDeque<f32> {
        &self.cpu.0
    }

    pub fn memory_history(&self) -> &VecDeque<f32> {
        &self.memory.0
    }

    pub fn core_history(&self, index: usize) -> Option<&VecDeque<f32>> {
        self.core_history.get(index).map(|history| &history.0)
    }

    pub fn cpu_latest(&self) -> Option<f32> {
        self.cpu.0.back().copied()
    }

    #[cfg(test)]
    pub(crate) fn preview() -> Self {
        fn history(points: impl Iterator<Item = f32>) -> History {
            let mut history = History::default();
            for value in points {
                history.push(Some(value));
            }
            history
        }
        let cpu = history((0..HISTORY).map(|i| {
            let t = i as f32 / 10.;
            42. + 18. * (t * 0.7).sin() + 9. * (t * 1.9).cos()
        }));
        let memory = history((0..HISTORY).map(|i| {
            let t = i as f32 / 10.;
            44.2 + 2.5 * (t * 0.35).sin() + 1.2 * (t * 1.3).cos()
        }));
        let core_history = (0..12)
            .map(|core| {
                let base = 24. + core as f32 * 2.6;
                history((0..HISTORY).map(move |i| {
                    let t = i as f32 / 10.;
                    (base
                        + 20. * (t * 0.8 + core as f32 * 0.6).sin()
                        + 13. * (t * 2.1 + core as f32).cos())
                    .clamp(2., 96.)
                }))
            })
            .collect();
        let total = 34_250_000_000u64;
        let used = 14_020_000_000u64;
        Self {
            last: Some(Instant::now()),
            previous: None,
            cpu,
            memory,
            previous_cores: None,
            core_history,
            initialized: true,
            info: CpuInfo {
                name: "Intel(R) Core(TM) i5-10400F CPU @ 2.90GHz".into(),
                base_mhz: 2904,
                physical_cores: 6,
                logical_cores: 12,
                packages: 1,
            },
            memory_stats: MemoryStats {
                total_bytes: total,
                used_bytes: used,
                available_bytes: total - used,
                usage_percent: used as f32 / total as f32 * 100.,
                commit_used_bytes: 16_800_000_000,
                commit_limit_bytes: 38_600_000_000,
                cache_bytes: 1_900_000_000,
                paged_pool_bytes: 520_000_000,
                nonpaged_pool_bytes: 310_000_000,
                processes: 132,
                threads: 2_481,
                handles: 91_234,
            },
            speed_mhz: 4_118,
            uptime_secs: 2 * 86_400 + 3 * 3_600 + 15 * 60 + 42,
        }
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

    fn clear(&mut self) {
        self.0.clear();
    }

    fn card(&self, ui: &mut Ui<'_>, label: &str, color: Color) -> (bool, Anchor) {
        let value = self
            .0
            .back()
            .map_or_else(|| "—".to_owned(), |v| format!("{v:.0}%"));
        let ((), response) = ui
            .row()
            .size(CARD_WIDTH, CARD_HEIGHT)
            .rounded(5)
            .overflow_hidden()
            .bg(Color::hex(0x292929))
            .hover(|style| style.bg(Color::hex(0x333333)))
            .children_with_response(|ui| {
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
        let rect = response.rect();
        (response.hovered(), Anchor::new(rect.x, rect.w))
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

    #[test]
    fn memory_stats_convert_pages_and_clamp_available() {
        let perf = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            CommitTotal: 100,
            CommitLimit: 200,
            CommitPeak: 150,
            PhysicalTotal: 1000,
            PhysicalAvailable: 1200,
            SystemCache: 10,
            KernelTotal: 80,
            KernelPaged: 5,
            KernelNonpaged: 3,
            PageSize: 4096,
            HandleCount: 7,
            ProcessCount: 8,
            ThreadCount: 9,
        };
        let stats = MemoryStats::from_performance(&perf);
        assert_eq!(stats.total_bytes, 1000 * 4096);
        assert_eq!(stats.available_bytes, 1000 * 4096);
        assert_eq!(stats.used_bytes, 0);
        assert_eq!(stats.usage_percent, 0.);
        assert_eq!(stats.commit_used_bytes, 100 * 4096);
        assert_eq!(stats.commit_limit_bytes, 200 * 4096);
        assert_eq!(stats.cache_bytes, 10 * 4096);
        assert_eq!(stats.paged_pool_bytes, 5 * 4096);
        assert_eq!(stats.nonpaged_pool_bytes, 3 * 4096);
        assert_eq!(stats.processes, 8);
        assert_eq!(stats.threads, 9);
        assert_eq!(stats.handles, 7);

        let half = PERFORMANCE_INFORMATION {
            PhysicalAvailable: 400,
            ..perf
        };
        let stats = MemoryStats::from_performance(&half);
        assert_eq!(stats.used_bytes, 600 * 4096);
        assert!((stats.usage_percent - 60.).abs() < 0.001);
    }

    #[test]
    fn refresh_initializes_system_info_and_memory_stats() {
        let mut metrics = Metrics::default();
        let delay = metrics.refresh();
        assert!(delay <= INTERVAL);
        let info = metrics.info();
        assert!(info.logical_cores >= 1);
        assert!(info.physical_cores >= 1);
        assert!(info.physical_cores <= info.logical_cores);
        assert!(metrics.logical_cores() >= 1);
        assert!(metrics.memory_stats().total_bytes > 0);
        assert!(metrics.memory_history().len() <= 1);
        assert!(metrics.core_history(0).is_some());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn cpuid_topology_is_bounded_by_logical_processors() {
        let logical = detect_logical_cores();
        if let Some((cores, packages)) = cpuid_topology(logical) {
            assert!(cores >= 1 && cores <= logical);
            assert!(packages >= 1 && packages <= logical);
        }
    }

    #[test]
    fn processor_performance_times_match_system_times_layout() {
        assert_eq!(size_of::<ProcessorPerformance>(), 48);
        let sample = ProcessorPerformance {
            idle_time: 600,
            kernel_time: 700,
            user_time: 300,
            ..Default::default()
        };
        let times = sample.times();
        assert_eq!(times.idle, 600);
        assert_eq!(times.total, 1000);
        let next = ProcessorPerformance {
            idle_time: 750,
            kernel_time: 800,
            user_time: 400,
            ..Default::default()
        }
        .times();
        assert_eq!(next.usage_since(&times), Some(25.));
    }
}
