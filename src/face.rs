use anyhow::{bail, Context, Result};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;

/// A face center in normalized picture coordinates: 0 = left edge, 1 = right edge.
#[derive(Clone, Copy, Debug)]
pub struct FacePoint {
    pub t: f64,
    pub x: f64,
}

pub struct FacePath {
    pub points: Vec<FacePoint>,
    /// Width of the footage after scaling its height to 1920.
    pub scaled_width: f64,
}

impl FacePath {
    /// Crop x in output pixels for every second of the clip.
    pub fn crop_samples(&self, duration: f64) -> Vec<(f64, f64)> {
        if self.points.is_empty() || duration <= 0.0 {
            return vec![(0.0, 0.0)];
        }
        let max_x = (self.scaled_width - 1080.0).max(0.0);
        let steps = duration.ceil().max(1.0) as usize;
        let mut samples = Vec::with_capacity(steps + 1);
        let mut index = 0usize;
        for step in 0..=steps {
            let t = (step as f64).min(duration);
            while index + 1 < self.points.len() && self.points[index + 1].t < t {
                index += 1;
            }
            let x = if t <= self.points[0].t {
                self.points[0].x
            } else if index + 1 >= self.points.len() {
                self.points[self.points.len() - 1].x
            } else {
                let left = self.points[index];
                let right = self.points[index + 1];
                let span = (right.t - left.t).max(0.001);
                let fraction = ((t - left.t) / span).clamp(0.0, 1.0);
                left.x + (right.x - left.x) * fraction
            };
            let pixel = (x * self.scaled_width - 540.0).clamp(0.0, max_x);
            samples.push((t, pixel));
        }

        // Three-point smoothing keeps the camera from twitching when the face box moves.
        for index in 1..samples.len().saturating_sub(1) {
            samples[index].1 =
                (samples[index - 1].1 + samples[index].1 * 2.0 + samples[index + 1].1) / 4.0;
        }
        samples
    }
}

/// FFmpeg crop-x expression: piecewise linear ramps between the samples.
pub fn crop_expression(samples: &[(f64, f64)]) -> String {
    let mut expression = format!("{:.2}", samples.first().map(|(_, x)| *x).unwrap_or(0.0));
    for pair in samples.windows(2) {
        let (t0, x0) = pair[0];
        let (t1, x1) = pair[1];
        let delta = x1 - x0;
        if delta.abs() < 0.01 {
            continue;
        }
        let span = (t1 - t0).max(0.001);
        expression.push_str(&format!("+({delta:.2})*clip((t-{t0:.3})/{span:.3},0,1)"));
    }
    expression
}

pub fn detect(source: &Path, start: f64, duration: f64) -> Result<FacePath> {
    let (width, height) = probe_size(source)?;
    if width == 0 || height == 0 {
        bail!("Не удалось определить размер видео");
    }
    let target_width = 480u32;
    let target_height =
        (((height as f64 * target_width as f64 / width as f64) / 2.0).round() as u32).max(2) * 2;
    let frame_size = (target_width * target_height * 4) as usize;
    let scaled_width = width as f64 * 1920.0 / height as f64;

    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command
        .arg("-v")
        .arg("error")
        .arg("-ss")
        .arg(format!("{start:.3}"))
        .arg("-t")
        .arg(format!("{duration:.3}"))
        .arg("-i")
        .arg(source)
        .arg("-vf")
        .arg(format!("fps=2,scale={target_width}:{target_height}"))
        .arg("-f")
        .arg("rawvideo")
        .arg("-pix_fmt")
        .arg("bgra")
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::paths::hide_console(&mut command);

    let mut child = crate::process::spawn(command)?;
    let stdout = child.stdout.take().context("Нет вывода ffmpeg")?;
    let mut reader = std::io::BufReader::new(stdout);

    let mut detector = Detector::new(target_width, target_height)?;
    let mut points = Vec::new();
    let mut buffer = vec![0u8; frame_size];
    let mut index = 0usize;
    while reader.read_exact(&mut buffer).is_ok() {
        let t = index as f64 / 2.0;
        if let Some(x) = detector.center(&buffer) {
            points.push(FacePoint { t, x });
        }
        index += 1;
    }
    let _ = child.wait();
    crate::process::unregister(child.id());

    if points.is_empty() {
        bail!("Лица не найдены");
    }
    Ok(FacePath {
        points,
        scaled_width,
    })
}

fn probe_size(source: &Path) -> Result<(u32, u32)> {
    let mut command = std::process::Command::new(crate::paths::ffprobe());
    command
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(source)
        .stdin(Stdio::null());
    crate::paths::hide_console(&mut command);
    let output = crate::process::output(command)?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut values = text.trim().split(',');
    let width = values.next().and_then(|value| value.trim().parse().ok());
    let height = values.next().and_then(|value| value.trim().parse().ok());
    match (width, height) {
        (Some(width), Some(height)) => Ok((width, height)),
        _ => bail!("Не удалось определить размер видео"),
    }
}

#[cfg(windows)]
struct Detector {
    detector: windows::Media::FaceAnalysis::FaceDetector,
    width: i32,
    height: i32,
}

#[cfg(windows)]
impl Detector {
    fn new(width: u32, height: u32) -> Result<Self> {
        use windows::Media::FaceAnalysis::FaceDetector;
        use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let supported = FaceDetector::IsSupported().unwrap_or(false);
        if !supported {
            bail!("Определение лиц недоступно в Windows");
        }
        let detector = FaceDetector::CreateAsync()
            .context("FaceDetector::CreateAsync")?
            .get()
            .context("Не удалось создать FaceDetector")?;
        Ok(Self {
            detector,
            width: width as i32,
            height: height as i32,
        })
    }

    fn center(&mut self, bgra: &[u8]) -> Option<f64> {
        use windows::core::Interface;
        use windows::Graphics::Imaging::{
            BitmapBufferAccessMode, BitmapPixelFormat, SoftwareBitmap,
        };
        use windows::Win32::System::WinRT::IMemoryBufferByteAccess;

        let bitmap =
            SoftwareBitmap::Create(BitmapPixelFormat::Bgra8, self.width, self.height).ok()?;
        {
            let buffer = bitmap.LockBuffer(BitmapBufferAccessMode::Write).ok()?;
            let reference = buffer.CreateReference().ok()?;
            let access: IMemoryBufferByteAccess = reference.cast().ok()?;
            let mut pointer = std::ptr::null_mut();
            let mut capacity = 0u32;
            unsafe {
                access.GetBuffer(&mut pointer, &mut capacity).ok()?;
                let size = bgra.len().min(capacity as usize);
                std::ptr::copy_nonoverlapping(bgra.as_ptr(), pointer, size);
            }
        }

        let faces = self.detector.DetectFacesAsync(&bitmap).ok()?.get().ok()?;
        let count = faces.Size().ok()?;
        let mut best: Option<(f64, f64)> = None;
        for index in 0..count {
            let face = faces.GetAt(index).ok()?;
            let bounds = face.FaceBox().ok()?;
            let area = bounds.Width as f64 * bounds.Height as f64;
            let center = (bounds.X as f64 + bounds.Width as f64 / 2.0) / self.width as f64;
            if best.map(|(best_area, _)| area > best_area).unwrap_or(true) {
                best = Some((area, center));
            }
        }
        best.map(|(_, center)| center.clamp(0.0, 1.0))
    }
}

#[cfg(not(windows))]
struct Detector;

#[cfg(not(windows))]
impl Detector {
    fn new(_width: u32, _height: u32) -> Result<Self> {
        bail!("Определение лиц поддерживается только в Windows")
    }

    fn center(&mut self, _bgra: &[u8]) -> Option<f64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_path_stays_inside_the_frame() {
        let path = FacePath {
            points: vec![FacePoint { t: 0.0, x: 0.1 }, FacePoint { t: 4.0, x: 0.9 }],
            scaled_width: 3413.0,
        };
        let samples = path.crop_samples(4.0);
        assert!(samples.iter().all(|(_, x)| *x >= 0.0 && *x <= 2333.0));
        assert!(samples.last().unwrap().1 > samples.first().unwrap().1);
        let expression = crop_expression(&samples);
        assert!(expression.contains("clip("));
    }
}
