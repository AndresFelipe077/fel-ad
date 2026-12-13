//! Pruebas de audio: PipeWire (vía pactl, en JSON) + mezclador ALSA (ganancia de hardware).

use serde_json::Value;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Source,
    Sink,
}

impl Kind {
    pub fn pactl(self) -> &'static str {
        match self {
            Kind::Source => "sources",
            Kind::Sink => "sinks",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub index: u64,
    pub name: String,
    pub description: String,
    pub api: String, // alsa | bluez5 | …
    pub card: Option<u32>,
    pub mute: bool,
    pub volume_pct: u32,
    pub is_default: bool,
}

fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn default_name(kind: Kind) -> String {
    let arg = match kind {
        Kind::Source => "get-default-source",
        Kind::Sink => "get-default-sink",
    };
    pactl(&[arg])
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Nodos de hardware reales (ALSA o Bluetooth), sin monitores ni nodos virtuales.
pub fn list(kind: Kind) -> Vec<Node> {
    let Some(json) = pactl(&["-f", "json", "list", kind.pactl()]) else {
        return vec![];
    };
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&json) else {
        return vec![];
    };
    let def = default_name(kind);
    arr.iter()
        .filter_map(|v| {
            let p = &v["properties"];
            let api = p["device.api"].as_str().unwrap_or("").to_string();
            if !(api == "alsa" || api == "bluez5") || p["device.class"].as_str() == Some("monitor")
            {
                return None;
            }
            let name = v["name"].as_str()?.to_string();
            if name.ends_with(".monitor") {
                return None;
            }
            let volume_pct = v["volume"]
                .as_object()
                .and_then(|o| o.values().next())
                .and_then(|c| c["value_percent"].as_str())
                .and_then(|s| s.trim_end_matches('%').trim().parse().ok())
                .unwrap_or(100);
            Some(Node {
                index: v["index"].as_u64()?,
                description: [
                    v["description"].as_str(),
                    p["device.description"].as_str(),
                    p["node.nick"].as_str(),
                ]
                .into_iter()
                .flatten()
                .find(|d| !d.is_empty() && *d != "(null)")
                .unwrap_or(&name)
                .to_string(),
                is_default: name == def,
                name,
                api,
                card: p["alsa.card"].as_str().and_then(|s| s.parse().ok()),
                mute: v["mute"].as_bool().unwrap_or(false),
                volume_pct,
            })
        })
        .collect()
}

pub fn find(kind: Kind, name: &str) -> Option<Node> {
    list(kind).into_iter().find(|n| n.name == name)
}

/// Espera a que PipeWire publique el nodo (tras conectar puede tardar un poco).
pub fn wait_for(kind: Kind, name: &str, timeout: Duration) -> Option<Node> {
    let t0 = Instant::now();
    loop {
        if let Some(n) = find(kind, name) {
            return Some(n);
        }
        if t0.elapsed() > timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

pub fn set_mute(kind: Kind, name: &str, mute: bool) {
    let cmd = match kind {
        Kind::Source => "set-source-mute",
        Kind::Sink => "set-sink-mute",
    };
    pactl(&[cmd, name, if mute { "1" } else { "0" }]);
}

pub fn set_volume_100(kind: Kind, name: &str) {
    let cmd = match kind {
        Kind::Source => "set-source-volume",
        Kind::Sink => "set-sink-volume",
    };
    pactl(&[cmd, name, "100%"]);
}

pub fn set_default(kind: Kind, name: &str) {
    let cmd = match kind {
        Kind::Source => "set-default-source",
        Kind::Sink => "set-default-sink",
    };
    pactl(&[cmd, name]);
}

// ───────────────────────── Ganancia de hardware (ALSA) ─────────────────────────

#[derive(Clone, Debug)]
pub struct HwGain {
    pub control: String,
    pub value: i64,
    pub min: i64,
    pub max: i64,
    pub switch_on: Option<bool>,
}

impl HwGain {
    pub fn pct(&self) -> u32 {
        if self.max <= self.min {
            return 100;
        }
        (((self.value - self.min) * 100) / (self.max - self.min)) as u32
    }
}

/// Lee el primer control de volumen de captura de la tarjeta (amixer, sin dependencias).
pub fn hw_capture_gain(card: u32) -> Option<HwGain> {
    let out = Command::new("amixer")
        .args(["-c", &card.to_string(), "contents"])
        .env("LC_ALL", "C.UTF-8")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut gain: Option<HwGain> = None;
    let mut switch_on = None;
    let mut cur_name = String::new();
    let mut cur_minmax = (0i64, 0i64);
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("numid=") {
            cur_name = rest
                .split("name='")
                .nth(1)
                .and_then(|s| s.split('\'').next())
                .unwrap_or("")
                .to_string();
        } else if l.starts_with("; type=") {
            let get = |k: &str| {
                l.split(',').find_map(|kv| {
                    kv.trim()
                        .strip_prefix(k)
                        .and_then(|v| v.parse::<i64>().ok())
                })
            };
            cur_minmax = (get("min=").unwrap_or(0), get("max=").unwrap_or(0));
        } else if let Some(v) = l.strip_prefix(": values=") {
            let lname = cur_name.to_lowercase();
            if !lname.contains("capture") {
                continue;
            }
            let first = v.split(',').next().unwrap_or("");
            if lname.ends_with("capture switch") && switch_on.is_none() {
                switch_on = Some(first == "on");
            } else if lname.ends_with("capture volume") && gain.is_none() {
                if let Ok(val) = first.parse() {
                    gain = Some(HwGain {
                        control: cur_name.clone(),
                        value: val,
                        min: cur_minmax.0,
                        max: cur_minmax.1,
                        switch_on: None,
                    });
                }
            }
        }
    }
    let mut g = gain?;
    g.switch_on = switch_on;
    Some(g)
}

pub fn fix_hw_gain(card: u32, g: &HwGain) {
    let c = card.to_string();
    let _ = Command::new("amixer")
        .args([
            "-q",
            "-c",
            &c,
            "cset",
            &format!("name={}", g.control),
            &g.max.to_string(),
        ])
        .status();
    if g.switch_on == Some(false) {
        let sw = g.control.replace("Volume", "Switch");
        let _ = Command::new("amixer")
            .args(["-q", "-c", &c, "cset", &format!("name={sw}"), "on"])
            .status();
    }
}

// ───────────────────────── Medidor en vivo del micrófono ─────────────────────────

/// Lee el micro en bloques de 50 ms y llama a `on_level(rms_lineal 0..1, pico 0..1)`.
/// Devuelve cuando `stop` se activa o el flujo termina.
pub fn meter(source: &str, stop: Arc<AtomicBool>, mut on_level: impl FnMut(f32, f32)) {
    let Ok(mut child) = Command::new("parec")
        .args([
            "-d",
            source,
            "--format=s16le",
            "--rate=48000",
            "--channels=1",
            "--raw",
            "--latency-msec=50",
            "--client-name=devcheck",
            "--stream-name=Prueba de micrófono",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let mut out = child.stdout.take().unwrap();
    let mut buf = vec![0u8; 2400 * 2];
    while !stop.load(Ordering::Relaxed) {
        if out.read_exact(&mut buf).is_err() {
            break;
        }
        let mut sum = 0f64;
        let mut peak = 0i32;
        for ch in buf.chunks_exact(2) {
            let s = i16::from_le_bytes([ch[0], ch[1]]) as i32;
            sum += (s * s) as f64;
            peak = peak.max(s.abs());
        }
        let rms = (sum / 2400.0).sqrt() as f32 / 32768.0;
        on_level(rms, peak as f32 / 32768.0);
    }
    let _ = child.kill();
    let _ = child.wait();
}

// ───────────────────────── Sonido de prueba ─────────────────────────

/// Reproduce un "ding-dong" corto y suave en la salida indicada.
pub fn play_chime(sink: &str) {
    let rate = 48000.0f32;
    let notes = [(880.0f32, 0.0f32), (659.25, 0.22)];
    let total = (rate * 0.9) as usize;
    let mut pcm = Vec::with_capacity(total * 4);
    for i in 0..total {
        let t = i as f32 / rate;
        let mut v = 0f32;
        for (f, start) in notes {
            if t >= start {
                let tt = t - start;
                let env = (tt * 400.0).min(1.0) * (-tt * 5.5).exp();
                v += (std::f32::consts::TAU * f * tt).sin() * env * 0.28
                    + (std::f32::consts::TAU * f * 2.0 * tt).sin() * env * 0.06;
            }
        }
        let s = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
        pcm.extend_from_slice(&s.to_le_bytes());
        pcm.extend_from_slice(&s.to_le_bytes());
    }
    if let Ok(mut child) = Command::new("pacat")
        .args([
            "--playback",
            "-d",
            sink,
            "--format=s16le",
            "--rate=48000",
            "--channels=2",
            "--raw",
            "--client-name=devcheck",
            "--stream-name=Sonido de prueba",
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&pcm);
        }
        let _ = child.wait();
    }
}
