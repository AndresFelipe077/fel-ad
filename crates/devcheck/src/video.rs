//! Prueba de cámara V4L2: capacidades, formatos, captura real de ~1,5 s.

use std::time::{Duration, Instant};
use v4l::Device;
use v4l::buffer::Type;
use v4l::format::FourCC;
use v4l::frameinterval::FrameIntervalEnum;
use v4l::framesize::FrameSizeEnum;
use v4l::io::mmap::Stream;
use v4l::io::traits::CaptureStream;
use v4l::video::Capture;

#[derive(Clone, Debug, Default)]
pub struct CamInfo {
    pub name: String,
    pub best: String, // "1920×1080 · 30 fps · MJPG"
}

pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

pub enum CamResult {
    Ok {
        fps: f32,
        luma: f32,
        res: (u32, u32),
        frame: Option<Frame>,
    },
    Busy,
    Error(String),
}

pub fn is_capture(path: &str) -> bool {
    Device::with_path(path)
        .and_then(|d| d.query_caps())
        .map(|c| {
            c.capabilities
                .contains(v4l::capability::Flags::VIDEO_CAPTURE)
                && !c
                    .capabilities
                    .contains(v4l::capability::Flags::META_CAPTURE)
        })
        .unwrap_or(false)
}

pub fn list_cameras() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/dev")
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path().to_string_lossy().into_owned())
                .filter(|p| p.starts_with("/dev/video"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v.into_iter().filter(|p| is_capture(p)).collect()
}

pub fn info(path: &str) -> Result<CamInfo, String> {
    let dev = Device::with_path(path).map_err(|e| e.to_string())?;
    let caps = dev.query_caps().map_err(|e| e.to_string())?;
    let name = caps
        .card
        .split(':')
        .next()
        .unwrap_or(&caps.card)
        .trim()
        .to_string();
    let mut best: Option<(u32, u32, f32, String)> = None;
    for f in dev.enum_formats().unwrap_or_default() {
        for fs in dev.enum_framesizes(f.fourcc).unwrap_or_default() {
            let (w, h) = match fs.size {
                FrameSizeEnum::Discrete(d) => (d.width, d.height),
                FrameSizeEnum::Stepwise(s) => (s.max_width, s.max_height),
            };
            let fps = dev
                .enum_frameintervals(f.fourcc, w, h)
                .unwrap_or_default()
                .iter()
                .map(|i| match &i.interval {
                    FrameIntervalEnum::Discrete(fr) => {
                        fr.denominator as f32 / fr.numerator.max(1) as f32
                    }
                    FrameIntervalEnum::Stepwise(s) => {
                        s.min.denominator as f32 / s.min.numerator.max(1) as f32
                    }
                })
                .fold(0f32, f32::max);
            let better = match &best {
                None => true,
                Some((bw, bh, bf, _)) => (w * h, fps as u32) > (bw * bh, *bf as u32),
            };
            if better {
                let cc = f.fourcc.str().unwrap_or("?").trim().to_string();
                best = Some((w, h, fps, cc));
            }
        }
    }
    let best = best
        .map(|(w, h, fps, cc)| format!("Hasta {w}×{h} · {fps:.0} fps · {cc}"))
        .unwrap_or_default();
    Ok(CamInfo { name, best })
}

fn is_busy(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(libc::EBUSY)
}

/// Captura ~1,5 s: mide fps reales, brillo medio y guarda el último fotograma.
pub fn capture_test(path: &str) -> CamResult {
    let dev = match Device::with_path(path) {
        Ok(d) => d,
        Err(e) if is_busy(&e) => return CamResult::Busy,
        Err(e) => return CamResult::Error(e.to_string()),
    };
    let formats: Vec<FourCC> = dev
        .enum_formats()
        .unwrap_or_default()
        .iter()
        .map(|f| f.fourcc)
        .collect();
    let mjpg = FourCC::new(b"MJPG");
    let yuyv = FourCC::new(b"YUYV");
    let want = if formats.contains(&mjpg) {
        mjpg
    } else if formats.contains(&yuyv) {
        yuyv
    } else {
        return CamResult::Error("Formato de vídeo no soportado por la prueba".into());
    };
    let mut fmt = match dev.format() {
        Ok(f) => f,
        Err(e) => return CamResult::Error(e.to_string()),
    };
    fmt.width = 640;
    fmt.height = 480;
    fmt.fourcc = want;
    let fmt = match dev.set_format(&fmt) {
        Ok(f) => f,
        Err(e) if is_busy(&e) => return CamResult::Busy,
        Err(e) => return CamResult::Error(e.to_string()),
    };
    let mut stream = match Stream::with_buffers(&dev, Type::VideoCapture, 4) {
        Ok(s) => s,
        Err(e) if is_busy(&e) => return CamResult::Busy,
        Err(e) => return CamResult::Error(e.to_string()),
    };

    let t0 = Instant::now();
    let mut first: Option<Instant> = None;
    let mut n = 0u32;
    let mut last: Vec<u8> = Vec::new();
    while t0.elapsed() < Duration::from_millis(1600) {
        match stream.next() {
            Ok((buf, meta)) => {
                let used = (meta.bytesused as usize).min(buf.len());
                if used == 0 {
                    continue;
                }
                if first.is_none() {
                    first = Some(Instant::now());
                } else {
                    n += 1;
                }
                last.clear();
                last.extend_from_slice(&buf[..used]);
            }
            Err(e) if is_busy(&e) => return CamResult::Busy,
            Err(e) => return CamResult::Error(e.to_string()),
        }
    }
    drop(stream);
    let Some(first) = first else {
        return CamResult::Error("La cámara no entregó ningún fotograma".into());
    };
    let fps = n as f32 / first.elapsed().as_secs_f32().max(0.001);
    let frame = if fmt.fourcc == mjpg {
        decode_mjpg(&last)
    } else {
        decode_yuyv(&last, fmt.width as usize, fmt.height as usize)
    };
    let luma = frame.as_ref().map(mean_luma).unwrap_or(0.0);
    CamResult::Ok {
        fps,
        luma,
        res: (fmt.width, fmt.height),
        frame,
    }
}

fn decode_mjpg(data: &[u8]) -> Option<Frame> {
    let mut d = jpeg_decoder::Decoder::new(data);
    let px = d.decode().ok()?;
    let info = d.info()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => px,
        jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|&l| [l, l, l]).collect(),
        _ => return None,
    };
    Some(Frame { w, h, rgb })
}

fn decode_yuyv(data: &[u8], w: usize, h: usize) -> Option<Frame> {
    if data.len() < w * h * 2 {
        return None;
    }
    let mut rgb = Vec::with_capacity(w * h * 3);
    for px in data[..w * h * 2].chunks_exact(4) {
        let (y0, u, y1, v) = (
            px[0] as f32,
            px[1] as f32 - 128.0,
            px[2] as f32,
            px[3] as f32 - 128.0,
        );
        for y in [y0, y1] {
            rgb.push((y + 1.402 * v).clamp(0.0, 255.0) as u8);
            rgb.push((y - 0.344 * u - 0.714 * v).clamp(0.0, 255.0) as u8);
            rgb.push((y + 1.772 * u).clamp(0.0, 255.0) as u8);
        }
    }
    Some(Frame { w, h, rgb })
}

fn mean_luma(f: &Frame) -> f32 {
    let mut s = 0u64;
    let mut n = 0u64;
    for px in f.rgb.chunks_exact(3).step_by(7) {
        s += (px[0] as u64 * 299 + px[1] as u64 * 587 + px[2] as u64 * 114) / 1000;
        n += 1;
    }
    if n == 0 { 0.0 } else { s as f32 / n as f32 }
}
