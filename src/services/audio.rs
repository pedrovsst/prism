//! Volume do PC e de cada app, saída de som, microfone, medidores e o espectro da música.
//! Tudo roda em threads próprias, para não travar a tela.
use egui::Context;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl, IAudioMeterInformation,
};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, Result, implement, interface};

/// Marca as mudanças feitas pela ilha, para não mostrar o aviso de volume por causa delas.
const OURS: GUID = GUID::from_u128(0x6a1d_a6e1_3c7b_4d1e_9f52_11a5_1a5d_0c0a);
pub const BANDS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppLevel {
    /// Nome do processo, sem .exe
    pub name: String,
    pub path: String,
    pub volume: f32,
    pub muted: bool,
    /// Som saindo agora, 0 a 1
    pub peak: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub current: bool,
}

#[derive(Clone, Default)]
pub struct Levels {
    /// None quando não há saída de som
    pub master: Option<f32>,
    pub muted: bool,
    pub peak: f32,
    /// None quando não há microfone
    pub mic_muted: Option<bool>,
    pub apps: Vec<AppLevel>,
    pub devices: Vec<Device>,
    /// Aumenta a cada mudança de volume feita fora da ilha
    pub outside: u32,
}

/// Quanto trabalho vale a pena agora.
#[derive(Clone, Copy, PartialEq)]
pub enum Watch {
    /// Ilha recolhida: só espera avisos
    Off = 0,
    /// Volumes, de vez em quando
    Levels = 1,
    /// Volumes e medidores, várias vezes por segundo
    Meters = 2,
}

enum Cmd {
    Refresh,
    Outside,
    Master(f32),
    Mute(bool),
    Mic(bool),
    App(String, f32),
    AppMute(String, bool),
    Output(String),
}

pub struct Audio {
    levels: Arc<Mutex<Levels>>,
    bands: Arc<Mutex<[f32; BANDS]>>,
    watch: Arc<AtomicU8>,
    listen: Arc<AtomicU8>,
    /// Thread que ouve a música, para acordar quando for preciso
    listener: Option<std::thread::Thread>,
    tx: Sender<Cmd>,
}

impl Audio {
    pub fn start(ctx: Context) -> Self {
        let me = Self {
            levels: Arc::default(),
            bands: Arc::default(),
            watch: Arc::default(),
            listen: Arc::default(),
            listener: None,
            tx: channel().0,
        };
        let (tx, rx) = channel();
        let (levels, watch, events) = (me.levels.clone(), me.watch.clone(), tx.clone());
        std::thread::spawn(move || {
            com();
            let mut hook = Hook::default();
            let _ = hook.update(&events);
            let mut outside = false;
            loop {
                let new = read(watch.load(Ordering::Relaxed) == Watch::Meters as u8).unwrap_or_default();
                {
                    let mut l = levels.lock().unwrap();
                    let count = l.outside + outside as u32;
                    *l = Levels { outside: count, ..new };
                }
                if std::mem::take(&mut outside) {
                    ctx.request_repaint();
                }
                let wait = match watch.load(Ordering::Relaxed) {
                    0 => Duration::from_secs(5),
                    1 => Duration::from_millis(700),
                    _ => Duration::from_millis(33),
                };
                // Ao arrastar chegam muitos comandos: junta todos e lê os volumes uma vez só
                let mut next = rx.recv_timeout(wait);
                loop {
                    let done = match next {
                        Ok(Cmd::Refresh) => Ok(()),
                        Ok(Cmd::Outside) => {
                            outside = true;
                            Ok(())
                        }
                        Ok(Cmd::Master(v)) => set_master(v),
                        Ok(Cmd::Mute(on)) => endpoint(eRender).and_then(|e| unsafe { e.SetMute(on, &OURS) }),
                        Ok(Cmd::Mic(on)) => endpoint(eCapture).and_then(|e| unsafe { e.SetMute(on, &OURS) }),
                        Ok(Cmd::App(name, v)) => each(&name, |s| unsafe { s.SetMasterVolume(v.clamp(0.0, 1.0), &OURS) }),
                        Ok(Cmd::AppMute(name, on)) => each(&name, |s| unsafe { s.SetMute(on, &OURS) }),
                        Ok(Cmd::Output(id)) => set_output(&id),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    if let Err(e) = done {
                        eprintln!("[volume] {e}");
                    }
                    next = rx.recv_timeout(Duration::from_millis(8));
                }
                // Trocou de fone para caixa: passa a ouvir o aparelho novo
                let _ = hook.update(&events);
            }
        });

        let (bands, listen) = (me.bands.clone(), me.listen.clone());
        let listener = std::thread::spawn(move || {
            com();
            loop {
                if listen.load(Ordering::Relaxed) == 0 {
                    *bands.lock().unwrap() = [0.0; BANDS];
                    std::thread::park();
                } else if spectrum(&bands, &listen).is_err() {
                    std::thread::sleep(Duration::from_millis(800));
                }
            }
        });
        Self { tx, listener: Some(listener.thread().clone()), ..me }
    }

    pub fn levels(&self) -> Levels {
        self.levels.lock().unwrap().clone()
    }

    /// Força das faixas de frequência da música, do grave ao agudo, 0 a 1.
    pub fn bands(&self) -> [f32; BANDS] {
        *self.bands.lock().unwrap()
    }

    /// Diz quanto observar. Chamado a cada quadro; só age quando muda.
    pub fn watch(&self, w: Watch, spectrum: bool) {
        if self.watch.swap(w as u8, Ordering::Relaxed) != w as u8 && w != Watch::Off {
            let _ = self.tx.send(Cmd::Refresh);
        }
        if self.listen.swap(spectrum as u8, Ordering::Relaxed) == 0 && spectrum {
            if let Some(t) = &self.listener {
                t.unpark();
            }
        }
    }

    pub fn set_master(&self, v: f32) {
        let mut l = self.levels.lock().unwrap();
        l.master = Some(v);
        if l.muted && v > 0.0 {
            l.muted = false;
            let _ = self.tx.send(Cmd::Mute(false));
        }
        let _ = self.tx.send(Cmd::Master(v));
    }

    pub fn set_muted(&self, on: bool) {
        self.levels.lock().unwrap().muted = on;
        let _ = self.tx.send(Cmd::Mute(on));
    }

    pub fn set_mic_muted(&self, on: bool) {
        self.levels.lock().unwrap().mic_muted = Some(on);
        let _ = self.tx.send(Cmd::Mic(on));
    }

    pub fn set_app(&self, name: &str, v: f32) {
        self.edit(name, |a| a.volume = v);
        let _ = self.tx.send(Cmd::App(name.into(), v));
    }

    pub fn set_app_muted(&self, name: &str, on: bool) {
        self.edit(name, |a| a.muted = on);
        let _ = self.tx.send(Cmd::AppMute(name.into(), on));
    }

    pub fn set_output(&self, id: &str) {
        for d in &mut self.levels.lock().unwrap().devices {
            d.current = d.id == id;
        }
        let _ = self.tx.send(Cmd::Output(id.into()));
    }

    fn edit(&self, name: &str, f: impl Fn(&mut AppLevel)) {
        self.levels.lock().unwrap().apps.iter_mut().filter(|a| a.name == name).for_each(f);
    }
}

fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn device(flow: EDataFlow) -> Result<IMMDevice> {
    unsafe { devices()?.GetDefaultAudioEndpoint(flow, eMultimedia) }
}

fn endpoint(flow: EDataFlow) -> Result<IAudioEndpointVolume> {
    unsafe { device(flow)?.Activate(CLSCTX_ALL, None) }
}

fn set_master(v: f32) -> Result<()> {
    unsafe { endpoint(eRender)?.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), &OURS) }
}

/// Texto que o Windows aloca e o chamador precisa liberar.
fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn device_id(d: &IMMDevice) -> Result<String> {
    unsafe { Ok(take(d.GetId()?)) }
}

// ---------- aviso de mudança de volume ----------

#[implement(IAudioEndpointVolumeCallback)]
struct OnVolume(Sender<Cmd>);

impl IAudioEndpointVolumeCallback_Impl for OnVolume_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        let by_us = unsafe { data.as_ref() }.is_some_and(|d| d.guidEventContext == OURS);
        let _ = self.0.send(if by_us { Cmd::Refresh } else { Cmd::Outside });
        Ok(())
    }
}

#[derive(Default)]
struct Hook {
    id: String,
    live: Option<(IAudioEndpointVolume, IAudioEndpointVolumeCallback)>,
}

impl Hook {
    fn update(&mut self, tx: &Sender<Cmd>) -> Result<()> {
        let dev = device(eRender)?;
        let id = device_id(&dev)?;
        if id == self.id {
            return Ok(());
        }
        if let Some((ep, cb)) = self.live.take() {
            unsafe {
                let _ = ep.UnregisterControlChangeNotify(&cb);
            }
        }
        let ep: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None)? };
        let cb: IAudioEndpointVolumeCallback = OnVolume(tx.clone()).into();
        unsafe { ep.RegisterControlChangeNotify(&cb)? };
        self.live = Some((ep, cb));
        self.id = id;
        Ok(())
    }
}

// ---------- leitura ----------

/// Sessões de áudio com processo (os sons do sistema ficam de fora).
fn sessions(dev: &IMMDevice) -> Result<Vec<(String, IAudioSessionControl2)>> {
    let mut found = Vec::new();
    unsafe {
        let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None)?;
        let list = mgr.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let Ok(c) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
            if c.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                continue;
            }
            // A própria ilha ouve a saída para mover as barrinhas: não é um app com som
            if let Some(path) = c.GetProcessId().ok().filter(|&p| p != std::process::id()).and_then(process_path) {
                found.push((path, c));
            }
        }
    }
    Ok(found)
}

pub fn process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        ok.ok()?;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn stem(path: &str) -> String {
    std::path::Path::new(path).file_stem().map_or(path.into(), |s| s.to_string_lossy().into_owned())
}

/// Um app pode abrir várias sessões, então a mudança vale para todas elas.
fn each(name: &str, f: impl Fn(&ISimpleAudioVolume) -> Result<()>) -> Result<()> {
    for (path, s) in sessions(&device(eRender)?)? {
        if stem(&path) == name {
            f(&s.cast()?)?;
        }
    }
    Ok(())
}

fn read(meters: bool) -> Result<Levels> {
    let mic_muted = endpoint(eCapture).and_then(|e| unsafe { e.GetMute() }).ok().map(|m| m.as_bool());
    let dev = match device(eRender) {
        Ok(d) => d,
        Err(_) => return Ok(Levels { mic_muted, ..Default::default() }),
    };
    unsafe {
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
        let peak = if meters {
            dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).and_then(|m| m.GetPeakValue()).unwrap_or(0.0)
        } else {
            0.0
        };
        let mut apps: Vec<AppLevel> = vec![];
        for (path, s) in sessions(&dev).unwrap_or_default() {
            let Ok(v) = s.cast::<ISimpleAudioVolume>() else { continue };
            let now = if meters { s.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0) } else { 0.0 };
            let name = stem(&path);
            if let Some(a) = apps.iter_mut().find(|a| a.name == name) {
                a.peak = a.peak.max(now);
                continue;
            }
            apps.push(AppLevel {
                name,
                path,
                volume: v.GetMasterVolume().unwrap_or(1.0),
                muted: v.GetMute().is_ok_and(|m| m.as_bool()),
                peak: now,
            });
        }
        apps.sort_by_key(|a| a.name.to_lowercase());
        Ok(Levels {
            master: Some(ep.GetMasterVolumeLevelScalar()?),
            muted: ep.GetMute()?.as_bool(),
            peak,
            mic_muted,
            apps,
            devices: outputs(&device_id(&dev)?).unwrap_or_default(),
            outside: 0,
        })
    }
}

fn outputs(current: &str) -> Result<Vec<Device>> {
    unsafe {
        let list = devices()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut out = vec![];
        for i in 0..list.GetCount()? {
            let d = list.Item(i)?;
            let id = device_id(&d)?;
            let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            out.push(Device { current: id == current, id, name });
        }
        Ok(out)
    }
}

// ---------- troca da saída de som ----------

// O Windows não publica esta interface, mas é a mesma que o painel de som usa desde o Windows 7.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn _r0(&self) -> HRESULT;
    unsafe fn _r1(&self) -> HRESULT;
    unsafe fn _r2(&self) -> HRESULT;
    unsafe fn _r3(&self) -> HRESULT;
    unsafe fn _r4(&self) -> HRESULT;
    unsafe fn _r5(&self) -> HRESULT;
    unsafe fn _r6(&self) -> HRESULT;
    unsafe fn _r7(&self) -> HRESULT;
    unsafe fn _r8(&self) -> HRESULT;
    unsafe fn _r9(&self) -> HRESULT;
    unsafe fn set_default(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

fn set_output(id: &str) -> Result<()> {
    const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY, None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy.set_default(PCWSTR(wide.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

// ---------- espectro da música ----------

const FFT: usize = 1024;

/// Ouve o que está saindo na caixa de som e separa em faixas, até `listen` virar zero.
fn spectrum(bands: &Mutex<[f32; BANDS]>, listen: &AtomicU8) -> Result<()> {
    unsafe {
        let dev = device(eRender)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let f = *format;
        let ready = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, format, None);
        CoTaskMemFree(Some(format as _));
        ready?;
        // O misturador do Windows sempre trabalha em ponto flutuante de 32 bits
        if f.wBitsPerSample != 32 {
            std::thread::sleep(Duration::from_secs(5));
            return Ok(());
        }
        let (channels, rate) = (f.nChannels as usize, f.nSamplesPerSec as f32);
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut ring = [0.0_f32; FFT];
        let (mut at, mut quiet) = (0, 0);
        while listen.load(Ordering::Relaxed) != 0 {
            std::thread::sleep(Duration::from_millis(16));
            let mut got = false;
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let samples = std::slice::from_raw_parts(data as *const f32, if silent { 0 } else { frames as usize * channels });
                for frame in samples.chunks_exact(channels) {
                    ring[at] = frame.iter().sum::<f32>() / channels as f32;
                    at = (at + 1) % FFT;
                }
                got |= !silent;
                capture.ReleaseBuffer(frames)?;
            }
            quiet = if got { 0 } else { quiet + 1 };
            let target = if quiet > 4 { [0.0; BANDS] } else { analyze(&ring, at, rate) };
            let mut b = bands.lock().unwrap();
            for i in 0..BANDS {
                // Sobe rápido e desce devagar, como um medidor de verdade
                let k = if target[i] > b[i] { 0.55 } else { 0.16 };
                b[i] += (target[i] - b[i]) * k;
            }
        }
        client.Stop()
    }
}

/// Força de cada faixa, de 0 a 1, nas últimas `FFT` amostras.
fn analyze(ring: &[f32; FFT], start: usize, rate: f32) -> [f32; BANDS] {
    use std::f32::consts::TAU;
    let mut re: Vec<f32> = (0..FFT)
        .map(|i| ring[(start + i) % FFT] * (0.5 - 0.5 * (TAU * i as f32 / FFT as f32).cos()))
        .collect();
    let mut im = vec![0.0; FFT];
    fft(&mut re, &mut im);
    const EDGES: [f32; BANDS + 1] = [40.0, 140.0, 420.0, 1400.0, 4200.0, 14000.0];
    std::array::from_fn(|b| {
        let bin = |hz: f32| ((hz * FFT as f32 / rate).round() as usize).clamp(1, FFT / 2 - 1);
        let (a, z) = (bin(EDGES[b]), bin(EDGES[b + 1]).max(bin(EDGES[b]) + 1));
        let top = (a..z).map(|i| re[i].hypot(im[i])).fold(0.0, f32::max) / (FFT as f32 / 4.0);
        // Os agudos têm menos energia, então ganham um reforço
        let db = 20.0 * (top * (1.0 + b as f32 * 0.9)).max(1e-6).log10();
        ((db + 52.0) / 46.0).clamp(0.0, 1.0)
    })
}

/// Transformada rápida de Fourier no próprio lugar. O tamanho precisa ser potência de 2.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = -std::f32::consts::TAU / len as f32;
        for i in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (step * k as f32).sin_cos();
                let (a, b) = (i + k, i + k + len / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                re[a] += x;
                im[a] += y;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_up_only_its_band() {
        for (hz, band) in [(80.0, 0), (250.0, 1), (800.0, 2), (2500.0, 3), (8000.0, 4)] {
            let mut ring = [0.0; FFT];
            for (i, s) in ring.iter_mut().enumerate() {
                *s = 0.5 * (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin();
            }
            let b = analyze(&ring, 0, 48000.0);
            let loudest = (0..BANDS).max_by(|&x, &y| b[x].total_cmp(&b[y])).unwrap();
            assert_eq!(loudest, band, "{hz} Hz: {b:?}");
        }
        assert_eq!(analyze(&[0.0; FFT], 0, 48000.0), [0.0; BANDS]);
    }
}
