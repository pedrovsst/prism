//! Gravação da tela em MP4 (H.264) com o som do PC. A imagem sai da duplicação de tela e é
//! codificada na placa de vídeo, sem passar pela memória comum. A ilha não aparece no vídeo.
use super::capture::{Done, Outbox};
use super::system;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HICON, ICONINFO,
};
use windows::core::{HSTRING, Interface, Result};

const FPS: u32 = 30;
/// Texturas em rodízio: o codificador ainda lê as últimas quando a próxima chega.
const POOL: usize = 10;

pub struct Recorder {
    stop: Arc<AtomicBool>,
    pub since: Instant,
}

impl Recorder {
    pub fn start(out: &Outbox) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, out) = (stop.clone(), out.clone());
        std::thread::spawn(move || {
            let path = system::media_folder("Videos").join(format!("Tela {}.mp4", system::file_stamp()));
            let done = match record(&path, &flag) {
                Ok(()) => Done::Video(path),
                Err(e) => {
                    let _ = std::fs::remove_file(&path);
                    Done::Failed(format!("A gravação falhou: {}", e.message()))
                }
            };
            flag.store(true, Ordering::Relaxed);
            out.send(done);
        });
        Self { stop, since: Instant::now() }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Terminou, por pedido ou por erro.
    pub fn ended(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Screen {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    output: IDXGIOutput1,
    dup: Option<IDXGIOutputDuplication>,
    size: (u32, u32),
    /// Última imagem completa da tela
    last: ID3D11Texture2D,
    pool: Vec<ID3D11Texture2D>,
    turn: usize,
}

fn texture(dev: &ID3D11Device, size: (u32, u32), gdi: bool) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: if gdi { D3D11_RESOURCE_MISC_GDI_COMPATIBLE.0 as u32 } else { 0 },
        ..Default::default()
    };
    let mut tex = None;
    unsafe { dev.CreateTexture2D(&desc, None, Some(&mut tex))? };
    Ok(tex.expect("criou"))
}

impl Screen {
    /// Monitor principal.
    fn open() -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let (adapter, output) = (0..)
                .map_while(|a| factory.EnumAdapters1(a).ok())
                .flat_map(|a| (0..).map_while({ let a = a.clone(); move |o| a.EnumOutputs(o).ok() }).map(move |o| (a.clone(), o)).collect::<Vec<_>>())
                .find(|(_, o)| {
                    o.GetDesc().is_ok_and(|d| {
                        let r = d.DesktopCoordinates;
                        d.AttachedToDesktop.as_bool() && r.left == 0 && r.top == 0
                    })
                })
                .ok_or_else(windows::core::Error::empty)?;
            let (mut dev, mut ctx) = (None, None);
            let adapter: IDXGIAdapter = adapter.cast()?;
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
            let (dev, ctx) = (dev.expect("criou"), ctx.expect("criou"));
            // O codificador usa a mesma placa a partir de outras threads
            let _ = dev.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let r = output.GetDesc()?.DesktopCoordinates;
            let size = ((r.right - r.left) as u32 & !1, (r.bottom - r.top) as u32 & !1);
            let last = texture(&dev, size, false)?;
            let pool = (0..POOL).map(|_| texture(&dev, size, true)).collect::<Result<_>>()?;
            Ok(Self { output: output.cast()?, dup: None, size, last, pool, turn: 0, dev, ctx })
        }
    }

    /// Espera até `wait` por uma imagem nova.
    fn update(&mut self, wait: Duration) -> Result<()> {
        unsafe {
            if self.dup.is_none() {
                match self.output.DuplicateOutput(&self.dev) {
                    Ok(d) => self.dup = Some(d),
                    Err(_) => {
                        std::thread::sleep(wait);
                        return Ok(()); // tela bloqueada ou trocando de modo: segue com a última imagem
                    }
                }
            }
            let dup = self.dup.as_ref().expect("acabou de criar");
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match dup.AcquireNextFrame(wait.as_millis() as u32, &mut info, &mut res) {
                Ok(()) => {
                    if let (Some(res), true) = (res, info.LastPresentTime != 0) {
                        let tex: ID3D11Texture2D = res.cast()?;
                        let part = D3D11_BOX { left: 0, top: 0, right: self.size.0, bottom: self.size.1, front: 0, back: 1 };
                        self.ctx.CopySubresourceRegion(&self.last, 0, 0, 0, 0, &tex, 0, Some(&part));
                    }
                    dup.ReleaseFrame()?;
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                Err(_) => self.dup = None,
            }
        }
        Ok(())
    }

    /// Imagem atual com o cursor desenhado, pronta para o codificador.
    fn frame(&mut self) -> Result<IMFMediaBuffer> {
        self.turn = (self.turn + 1) % POOL;
        let tex = &self.pool[self.turn];
        unsafe {
            self.ctx.CopyResource(tex, &self.last);
            draw_cursor(tex);
            let buf = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, tex, 0, false)?;
            buf.SetCurrentLength(buf.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
            Ok(buf)
        }
    }
}

/// A duplicação de tela não inclui o cursor, então ele é desenhado por cima.
unsafe fn draw_cursor(tex: &ID3D11Texture2D) {
    unsafe {
        let mut c = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
        if GetCursorInfo(&mut c).is_err() || c.flags != CURSOR_SHOWING {
            return;
        }
        let icon = HICON(c.hCursor.0);
        let mut info = ICONINFO::default();
        if GetIconInfo(icon, &mut info).is_err() {
            return;
        }
        let _ = DeleteObject(info.hbmMask.into());
        let _ = DeleteObject(info.hbmColor.into());
        if let Ok(surface) = tex.cast::<IDXGISurface1>() {
            if let Ok(dc) = surface.GetDC(false) {
                let (x, y) = (c.ptScreenPos.x - info.xHotspot as i32, c.ptScreenPos.y - info.yHotspot as i32);
                let _ = DrawIconEx(dc, x, y, icon, 0, 0, 0, None, DI_NORMAL);
                let _ = surface.ReleaseDC(None);
            }
        }
    }
}

/// Som que sai na caixa, em 16 bits.
struct Sound {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    rate: u32,
    /// Quadros já mandados para o vídeo
    sent: u64,
}

impl Sound {
    /// None quando não há som ou o formato não serve para o AAC.
    fn open() -> Option<Self> {
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let client: IAudioClient = all.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?.Activate(CLSCTX_ALL, None).ok()?;
            let format = client.GetMixFormat().ok()?;
            let f = *format;
            let ready = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 10_000_000, 0, format, None);
            CoTaskMemFree(Some(format as _));
            ready.ok()?;
            let (channels, rate, bits) = (f.nChannels as usize, f.nSamplesPerSec, f.wBitsPerSample);
            if bits != 32 || !matches!(rate, 44100 | 48000) || channels == 0 {
                return None;
            }
            let capture = client.GetService().ok()?;
            client.Start().ok()?;
            Some(Self { client, capture, channels, rate, sent: 0 })
        }
    }

    /// Tudo que tocou desde a última vez, em estéreo. Preenche os silêncios para o som não adiantar.
    fn read(&mut self, elapsed: Duration) -> Result<Vec<i16>> {
        let mut out: Vec<i16> = vec![];
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    out.resize(out.len() + frames as usize * 2, 0);
                } else {
                    let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * self.channels);
                    for f in samples.chunks_exact(self.channels) {
                        let to = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
                        out.extend([to(f[0]), to(*f.get(1).unwrap_or(&f[0]))]);
                    }
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        // Sem nada tocando, o Windows não manda pacote nenhum
        let want = ((elapsed.as_secs_f64() - 0.12) * self.rate as f64).max(0.0) as u64;
        let have = self.sent + out.len() as u64 / 2;
        if want > have {
            out.resize(out.len() + (want - have) as usize * 2, 0);
        }
        Ok(out)
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

unsafe fn video_type(kind: &windows::core::GUID, size: (u32, u32)) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, kind)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(size.0, size.1))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        Ok(t)
    }
}

unsafe fn audio_type(kind: &windows::core::GUID, rate: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, kind)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        Ok(t)
    }
}

fn record(path: &Path, stop: &AtomicBool) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let done = write(path, stop);
        let _ = MFShutdown();
        done
    }
}

unsafe fn write(path: &Path, stop: &AtomicBool) -> Result<()> {
    unsafe {
        let mut screen = Screen::open()?;
        let (mut token, mut manager) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.expect("criou");
        manager.ResetDevice(&screen.dev, token)?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 3)?;
        let attrs = attrs.expect("criou");
        attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)?;
        attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &attrs)?;

        let (w, h) = screen.size;
        let to = video_type(&MFVideoFormat_H264, screen.size)?;
        // Cerca de 9 Mbps em 1080p
        to.SetUINT32(&MF_MT_AVG_BITRATE, (w as u64 * h as u64 * FPS as u64 * 15 / 100).clamp(4_000_000, 40_000_000) as u32)?;
        to.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        let video = writer.AddStream(&to)?;
        writer.SetInputMediaType(video, &video_type(&MFVideoFormat_RGB32, screen.size)?, None)?;

        let mut sound = Sound::open();
        let audio = match &sound {
            Some(s) => {
                let to = audio_type(&MFAudioFormat_AAC, s.rate)?;
                to.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24000)?;
                let i = writer.AddStream(&to)?;
                let from = audio_type(&MFAudioFormat_PCM, s.rate)?;
                from.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                from.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, s.rate * 4)?;
                writer.SetInputMediaType(i, &from, None)?;
                i
            }
            None => 0,
        };
        writer.BeginWriting()?;

        let start = Instant::now();
        let step = Duration::from_secs(1) / FPS;
        let mut n = 0u32;
        // Garante uma primeira imagem antes de começar a gravar
        screen.update(Duration::from_millis(200))?;
        while !stop.load(Ordering::Relaxed) {
            let due = step * n;
            while start.elapsed() < due {
                screen.update((due - start.elapsed()).max(Duration::from_millis(1)))?;
            }
            screen.update(Duration::ZERO)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&screen.frame()?)?;
            sample.SetSampleTime(due.as_nanos() as i64 / 100)?;
            sample.SetSampleDuration(step.as_nanos() as i64 / 100)?;
            writer.WriteSample(video, &sample)?;
            if let Some(s) = &mut sound {
                let data = s.read(start.elapsed())?;
                if !data.is_empty() {
                    write_sound(&writer, audio, s, &data)?;
                }
            }
            // Se o PC engasgar, pula para o quadro certo em vez de atrasar o vídeo
            n = (n + 1).max((start.elapsed().as_secs_f64() * FPS as f64) as u32);
        }
        writer.Finalize()
    }
}

unsafe fn write_sound(writer: &IMFSinkWriter, stream: u32, s: &mut Sound, data: &[i16]) -> Result<()> {
    unsafe {
        let bytes = std::mem::size_of_val(data) as u32;
        let buf = MFCreateMemoryBuffer(bytes)?;
        let mut p = std::ptr::null_mut();
        buf.Lock(&mut p, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, p, bytes as usize);
        buf.Unlock()?;
        buf.SetCurrentLength(bytes)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buf)?;
        let time = |frames: u64| (frames as i128 * 10_000_000 / s.rate as i128) as i64;
        let frames = data.len() as u64 / 2;
        sample.SetSampleTime(time(s.sent))?;
        sample.SetSampleDuration(time(frames))?;
        s.sent += frames;
        writer.WriteSample(stream, &sample)
    }
}

/// Lê de volta um vídeo gravado: tamanho, duração em segundos, quantas trilhas e um quadro do meio (BGRA).
#[cfg(test)]
unsafe fn inspect(path: &Path) -> Result<((u32, u32), f64, u32, Vec<u8>)> {
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.unwrap();
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &attrs)?;
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(video, None, &t)?;
        let size = reader.GetCurrentMediaType(video)?.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let streams = (0..8).take_while(|&i| reader.GetNativeMediaType(i, 0).is_ok()).count() as u32;
        let dur = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?.to_string();
        let mut px = vec![];
        for _ in 0..20 {
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(video, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(s) = sample {
                let buf = s.ConvertToContiguousBuffer()?;
                let (mut p, mut len) = (std::ptr::null_mut(), 0);
                buf.Lock(&mut p, None, Some(&mut len))?;
                px = std::slice::from_raw_parts(p, len as usize).to_vec();
                buf.Unlock()?;
            }
        }
        Ok((((size >> 32) as u32, size as u32), dur.parse::<f64>().unwrap_or(0.0) / 1e7, streams, px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Grava dois segundos da tela de verdade e lê de volta.
    #[test]
    fn records_a_playable_video() {
        let path: PathBuf = std::env::temp_dir().join("prism-teste.mp4");
        let _ = std::fs::remove_file(&path);
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, file) = (stop.clone(), path.clone());
        std::thread::spawn(move || {
            // Conta a partir do arquivo criado: com o PC ocupado, abrir a placa de vídeo pode demorar
            let limit = Instant::now() + Duration::from_secs(20);
            while !file.exists() && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_secs(2));
            flag.store(true, Ordering::Relaxed);
        });
        record(&path, &stop).unwrap();
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
            let (size, secs, _, px) = inspect(&path).unwrap();
            assert!(size.0 >= 640 && size.1 >= 480, "{size:?}");
            assert!((1.5..3.2).contains(&secs), "{secs} s");
            // O decodificador alinha a altura em 16 linhas; as que sobram ficam no fim
            let need = (size.0 * size.1 * 4) as usize;
            assert!(px.len() >= need);
            let px = &px[..need];
            assert!(px.iter().any(|&b| b > 8), "o vídeo saiu preto");
            if let Some(dir) = std::env::var_os("SALVAR_QUADRO") {
                let px: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
                image::RgbImage::from_raw(size.0, size.1, px).unwrap().save(PathBuf::from(dir)).unwrap();
            }
        }
        let _ = std::fs::remove_file(&path);
    }
}
