use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

/// Captures everything the default output device is playing (WASAPI loopback).
pub struct Loopback {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<()>>>,
    raw: PathBuf,
    wav: PathBuf,
    format: AudioFormat,
}

#[derive(Clone, Copy, Debug)]
struct AudioFormat {
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    float: bool,
}

impl Loopback {
    pub fn start() -> Result<Self> {
        crate::paths::ensure_dirs()?;
        let directory = super::recorder::recordings_dir();
        std::fs::create_dir_all(&directory)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let raw = directory.join(format!("system-{stamp}.raw"));
        let wav = directory.join(format!("system-{stamp}.wav"));

        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let path = raw.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<AudioFormat>>();
        let thread = thread::spawn(move || capture(&path, flag, ready_tx));

        let format = match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(format)) => format,
            Ok(Err(error)) => {
                let _ = thread.join();
                let _ = std::fs::remove_file(&raw);
                return Err(error);
            }
            Err(_) => {
                let _ = thread.join();
                let _ = std::fs::remove_file(&raw);
                bail!("WASAPI не ответил за 5 секунд");
            }
        };

        Ok(Self {
            stop,
            thread: Some(thread),
            raw,
            wav,
            format,
        })
    }

    pub fn stop(mut self) -> Result<PathBuf> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
        if !self.raw.is_file() || self.raw.metadata().map(|meta| meta.len()).unwrap_or(0) < 128 {
            let _ = std::fs::remove_file(&self.raw);
            bail!("Системный звук не записался");
        }
        convert(&self.raw, &self.wav, self.format)?;
        let _ = std::fs::remove_file(&self.raw);
        Ok(self.wav)
    }
}

fn capture(
    path: &Path,
    stop: Arc<AtomicBool>,
    ready: std::sync::mpsc::Sender<Result<AudioFormat>>,
) -> Result<()> {
    #[cfg(not(windows))]
    {
        let _ = (path, stop, ready);
        bail!("WASAPI поддерживается только в Windows")
    }

    #[cfg(windows)]
    {
        use windows::Win32::Media::Audio::{
            eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
            MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
        };
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
        };

        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let result = (|| -> Result<AudioFormat> {
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                    .context("WASAPI: не удалось создать перечислитель устройств")?;
            let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
                .context("WASAPI: нет устройства воспроизведения")?;
            let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
                .context("WASAPI: не удалось активировать аудиоклиент")?;

            let format_ptr = unsafe { client.GetMixFormat() }
                .context("WASAPI: не удалось получить формат микшера")?;
            let wave = unsafe { *format_ptr };
            let format = AudioFormat {
                channels: wave.nChannels.max(1),
                sample_rate: wave.nSamplesPerSec.max(8000),
                block_align: wave.nBlockAlign.max(2),
                float: wave.wFormatTag == 3 || wave.wBitsPerSample == 32,
            };

            let initialized = unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    10_000_000,
                    0,
                    format_ptr,
                    None,
                )
            };
            unsafe { CoTaskMemFree(Some(format_ptr as *const _)) };
            initialized.context("WASAPI: не удалось открыть loopback-поток")?;

            let capture: IAudioCaptureClient = unsafe { client.GetService() }
                .context("WASAPI: не удалось получить capture-клиент")?;
            unsafe { client.Start() }.context("WASAPI: не удалось начать захват")?;
            ready.send(Ok(format)).ok();

            let mut file = File::create(path).context("WASAPI: не удалось создать файл")?;
            while !stop.load(Ordering::SeqCst) {
                let mut packet = unsafe { capture.GetNextPacketSize() }.unwrap_or(0);
                if packet == 0 {
                    thread::sleep(std::time::Duration::from_millis(20));
                    continue;
                }
                while packet > 0 {
                    let mut data: *mut u8 = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }
                        .context("WASAPI: не удалось прочитать буфер")?;
                    let bytes = frames as usize * format.block_align as usize;
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        file.write_all(&vec![0u8; bytes])?;
                    } else if !data.is_null() && bytes > 0 {
                        let slice = unsafe { std::slice::from_raw_parts(data, bytes) };
                        file.write_all(slice)?;
                    }
                    unsafe { capture.ReleaseBuffer(frames) }.ok();
                    packet = unsafe { capture.GetNextPacketSize() }.unwrap_or(0);
                }
            }
            unsafe {
                let _ = client.Stop();
            }
            file.flush()?;
            Ok(format)
        })();

        match result {
            Ok(_) => Ok(()),
            Err(error) => {
                ready.send(Err(error)).ok();
                Ok(())
            }
        }
    }
}

fn convert(raw: &Path, wav: &Path, format: AudioFormat) -> Result<()> {
    let input_format = if format.float { "f32le" } else { "s16le" };
    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(["-f", input_format])
        .args(["-ar", &format.sample_rate.to_string()])
        .args(["-ac", &format.channels.to_string()])
        .arg("-i")
        .arg(raw)
        .args(["-ac", "1", "-ar", "48000", "-c:a", "pcm_s16le"])
        .arg(wav)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    crate::paths::hide_console(&mut command);
    let output = crate::process::output(command)?;
    if !output.status.success() {
        bail!(
            "Не удалось подготовить системный звук: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}
