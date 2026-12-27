//! Uso do computador: processador, memória, disco, rede, placa de vídeo, bateria e programas pesados.
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::ProcessStatus::{K32EnumProcesses, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{PWSTR, w};

pub const HISTORY: usize = 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    pub path: String,
    /// Parte do processador inteiro, 0 a 1
    pub cpu: f32,
    pub memory: u64,
}

#[derive(Clone, Default)]
pub struct Stats {
    pub cpu: f32,
    pub gpu: Option<f32>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disk_free: u64,
    pub disk_total: u64,
    /// Bytes por segundo
    pub down: f64,
    pub up: f64,
    /// Carga de 0 a 1 e se está na tomada. None sem bateria
    pub battery: Option<(f32, bool)>,
    pub uptime: u64,
    pub cpu_log: VecDeque<f32>,
    pub mem_log: VecDeque<f32>,
    pub down_log: VecDeque<f32>,
    pub gpu_log: VecDeque<f32>,
    pub top: Vec<Program>,
}

#[derive(Clone)]
pub struct Monitor {
    stats: Arc<Mutex<Stats>>,
    on: Arc<AtomicBool>,
    thread: std::thread::Thread,
}

impl Monitor {
    pub fn start(ctx: egui::Context) -> Self {
        let (stats, on) = (Arc::new(Mutex::new(Stats::default())), Arc::new(AtomicBool::new(false)));
        let (s, o) = (stats.clone(), on.clone());
        let thread = std::thread::spawn(move || {
            let mut meter = Meter::new();
            loop {
                if !o.load(Ordering::Relaxed) {
                    std::thread::park();
                    meter = Meter::new();
                    std::thread::sleep(Duration::from_millis(250));
                }
                meter.sample(&s);
                ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        Self { stats, on, thread: thread.thread().clone() }
    }

    /// Só mede enquanto alguém olha.
    pub fn watch(&self, on: bool) {
        if self.on.swap(on, Ordering::Relaxed) != on && on {
            self.thread.unpark();
        }
    }

    pub fn get(&self) -> Stats {
        self.stats.lock().unwrap().clone()
    }
}

fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// Contador da placa de vídeo do próprio Windows.
struct Gpu {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Gpu {
    fn open() -> Option<Self> {
        unsafe {
            let mut g = Gpu { query: PDH_HQUERY::default(), counter: PDH_HCOUNTER::default() };
            if PdhOpenQueryW(None, 0, &mut g.query) != 0 {
                return None;
            }
            let path = w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage");
            if PdhAddEnglishCounterW(g.query, path, 0, &mut g.counter) != 0 {
                return None;
            }
            PdhCollectQueryData(g.query);
            Some(g)
        }
    }

    fn read(&self) -> Option<f32> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let (mut size, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            let mut buf = vec![0u64; size as usize / 8 + 1];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
                return None;
            }
            let all = std::slice::from_raw_parts(items, count as usize);
            let sum: f64 = all.iter().filter(|i| i.FmtValue.CStatus == 0).map(|i| i.FmtValue.Anonymous.doubleValue).sum();
            Some((sum / 100.0).clamp(0.0, 1.0) as f32)
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

struct Meter {
    cpu: (u64, u64),
    net: (u64, u64),
    at: Instant,
    gpu: Option<Gpu>,
    procs: HashMap<u32, u64>,
    turn: u32,
    peak_net: f64,
}

impl Meter {
    fn new() -> Self {
        Self { cpu: cpu_times(), net: net_bytes(), at: Instant::now(), gpu: Gpu::open(), procs: HashMap::new(), turn: 0, peak_net: 200_000.0 }
    }

    fn sample(&mut self, out: &Mutex<Stats>) {
        let secs = self.at.elapsed().as_secs_f64().max(0.05);
        self.at = Instant::now();
        let (idle, total) = cpu_times();
        let (di, dt) = (idle - self.cpu.0, total - self.cpu.1);
        self.cpu = (idle, total);
        let cpu = if dt > 0 { 1.0 - di as f32 / dt as f32 } else { 0.0 };
        let (down, up) = net_bytes();
        let rate = |new: u64, old: u64| new.saturating_sub(old) as f64 / secs;
        let (d, u) = (rate(down, self.net.0), rate(up, self.net.1));
        self.net = (down, up);
        self.peak_net = (self.peak_net * 0.97).max(d).max(200_000.0);
        let gpu = self.gpu.as_ref().and_then(Gpu::read);
        let (mem_used, mem_total) = memory();
        let (disk_free, disk_total) = disk();
        // A lista de programas é mais cara, então vai em um de cada dois segundos
        let top = self.turn.is_multiple_of(2).then(|| self.programs(dt));
        self.turn += 1;

        let mut s = out.lock().unwrap();
        let log = |q: &mut VecDeque<f32>, v: f32| {
            q.push_back(v);
            if q.len() > HISTORY {
                q.pop_front();
            }
        };
        log(&mut s.cpu_log, cpu);
        log(&mut s.mem_log, mem_used as f32 / mem_total.max(1) as f32);
        log(&mut s.down_log, (d / self.peak_net) as f32);
        log(&mut s.gpu_log, gpu.unwrap_or(0.0));
        *s = Stats {
            cpu,
            gpu,
            mem_used,
            mem_total,
            disk_free,
            disk_total,
            down: d,
            up: u,
            battery: battery(),
            uptime: unsafe { GetTickCount64() } / 1000,
            top: top.unwrap_or_else(|| std::mem::take(&mut s.top)),
            cpu_log: std::mem::take(&mut s.cpu_log),
            mem_log: std::mem::take(&mut s.mem_log),
            down_log: std::mem::take(&mut s.down_log),
            gpu_log: std::mem::take(&mut s.gpu_log),
        };
    }

    /// Os cinco programas mais pesados, somando os processos de mesmo nome.
    fn programs(&mut self, _: u64) -> Vec<Program> {
        let mut ids = vec![0u32; 4096];
        let mut used = 0;
        unsafe {
            if !K32EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut used).as_bool() {
                return vec![];
            }
        }
        ids.truncate(used as usize / 4);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let mut now = HashMap::new();
        let mut all: HashMap<String, Program> = HashMap::new();
        for pid in ids {
            let Some((path, time, memory)) = process(pid) else { continue };
            let before = self.procs.get(&pid).copied().unwrap_or(time);
            now.insert(pid, time);
            let name = std::path::Path::new(&path).file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned());
            let p = all.entry(name.clone()).or_insert_with(|| Program { name, path, ..Default::default() });
            // Tempo de processador em unidades de 100 ns; a lista é medida a cada dois segundos
            p.cpu += (time.saturating_sub(before) as f64 / 1e7 / 2.0 / cores) as f32;
            p.memory += memory;
        }
        self.procs = now;
        let mut top: Vec<Program> = all.into_values().collect();
        let weight = |p: &Program| p.cpu as f64 * 8.0 + p.memory as f64 / 4e9;
        top.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
        top.truncate(5);
        top
    }
}

fn process(pid: u32) -> Option<(String, u64, u64)> {
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let (mut a, mut b, mut kernel, mut user) = Default::default();
        let timed = GetProcessTimes(h, &mut a, &mut b, &mut kernel, &mut user);
        let mut mem = PROCESS_MEMORY_COUNTERS::default();
        let _ = K32GetProcessMemoryInfo(h, &mut mem, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
        let _ = CloseHandle(h);
        named.and(timed).ok()?;
        Some((String::from_utf16_lossy(&buf[..len as usize]), ticks(kernel) + ticks(user), mem.WorkingSetSize as u64))
    }
}

fn cpu_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe {
        let _ = GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user));
    }
    (ticks(idle), ticks(kernel) + ticks(user))
}

fn memory() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
    }
    (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys)
}

fn disk() -> (u64, u64) {
    let (mut free, mut total) = (0, 0);
    unsafe {
        let _ = GetDiskFreeSpaceExW(w!("C:\\"), Some(&mut free), Some(&mut total), None);
    }
    (free, total)
}

/// Bytes recebidos e enviados pelas placas de rede de verdade.
fn net_bytes() -> (u64, u64) {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return (0, 0);
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Bit 0: placa física. As virtuais repetiriam os mesmos bytes
        let sum = rows
            .iter()
            .filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 == 1 && r.OperStatus == IfOperStatusUp)
            .fold((0, 0), |a, r| (a.0 + r.InOctets, a.1 + r.OutOctets));
        FreeMibTable(table as _);
        sum
    }
}

/// Tipo da rede em uso.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Net {
    Off,
    Wifi,
    Cable,
}

pub fn network() -> Net {
    use windows::Win32::NetworkManagement::IpHelper::{GetBestInterface, GetIfEntry2, IF_TYPE_IEEE80211, MIB_IF_ROW2};
    let mut row = MIB_IF_ROW2::default();
    unsafe {
        // Só consulta a tabela de rotas do PC: nada é enviado para esse endereço
        if GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut row.InterfaceIndex) != 0 || GetIfEntry2(&mut row).is_err() {
            return Net::Off;
        }
    }
    if row.OperStatus != IfOperStatusUp {
        Net::Off
    } else if row.Type == IF_TYPE_IEEE80211 {
        Net::Wifi
    } else {
        Net::Cable
    }
}

pub fn battery() -> Option<(f32, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    (s.BatteryLifePercent <= 100 && s.BatteryFlag & 128 == 0).then(|| (s.BatteryLifePercent as f32 / 100.0, s.ACLineStatus == 1))
}

/// "1,2 GB", "340 MB".
pub fn size(bytes: f64) -> String {
    let (v, unit) = if bytes >= 1024.0 * 1024.0 * 1024.0 {
        (bytes / 1024.0 / 1024.0 / 1024.0, "GB")
    } else if bytes >= 1024.0 * 1024.0 {
        (bytes / 1024.0 / 1024.0, "MB")
    } else {
        (bytes / 1024.0, "KB")
    };
    if v >= 100.0 || unit == "KB" { format!("{v:.0} {unit}") } else { format!("{v:.1} {unit}").replace('.', ",") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_readable() {
        assert_eq!(size(500.0 * 1024.0), "500 KB");
        assert_eq!(size(1.5 * 1024.0 * 1024.0), "1,5 MB");
        assert_eq!(size(13.87 * 1024.0 * 1024.0 * 1024.0), "13,9 GB");
    }

    #[test]
    fn this_computer_has_memory_disk_and_a_processor() {
        let (used, total) = memory();
        assert!(used > 0 && used < total);
        let (free, total) = disk();
        assert!(free < total);
        let (idle, all) = cpu_times();
        assert!(idle > 0 && idle < all);
        assert!(process(std::process::id()).is_some_and(|p| p.0.ends_with(".exe") && p.2 > 0));
    }
}
