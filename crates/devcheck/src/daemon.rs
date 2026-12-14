//! Modo daemon: escucha conexiones/desconexiones y lanza la ventana de prueba.
//! Sin interfaz gráfica ni GPU: dos hilos dormidos esperando eventos.

use crate::audio::{self, Kind};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

enum Ev {
    Added(Target),
    Removed(String), // nombre legible
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Source(String),
    Sink(String),
    Video(String),
}

/// Ventana de agrupación: conectar una webcam genera eventos de vídeo + micro casi a la vez.
const SETTLE: Duration = Duration::from_millis(1800);
const MAX_WAIT: Duration = Duration::from_secs(5);

pub fn run() -> ! {
    let (tx, rx) = mpsc::channel::<Ev>();
    spawn_udev(tx.clone());
    spawn_pipewire(tx);
    eprintln!("devcheck: vigilando cámaras y dispositivos de audio…");

    let mut added: BTreeSet<Target> = BTreeSet::new();
    let mut removed: BTreeSet<String> = BTreeSet::new();
    let mut first: Option<Instant> = None;
    let mut last = Instant::now();
    loop {
        let timeout = if first.is_some() {
            SETTLE.saturating_sub(last.elapsed())
        } else {
            Duration::from_secs(3600)
        };
        match rx.recv_timeout(timeout) {
            Ok(ev) => {
                match ev {
                    Ev::Added(t) => {
                        added.insert(t);
                    }
                    Ev::Removed(n) => {
                        removed.insert(n);
                    }
                }
                first.get_or_insert_with(Instant::now);
                last = Instant::now();
                if first.map(|f| f.elapsed() < MAX_WAIT).unwrap_or(true) {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::process::exit(1),
        }
        if first.is_none() {
            continue;
        }
        first = None;
        if !removed.is_empty() {
            let names: Vec<_> = std::mem::take(&mut removed).into_iter().collect();
            notify(
                "🔌 Dispositivo desconectado",
                &format!(
                    "{}\nSi estabas grabando, revisa tu programa de grabación.",
                    names.join("\n")
                ),
            );
        }
        if !added.is_empty() {
            launch_window(std::mem::take(&mut added));
        }
    }
}

fn launch_window(targets: BTreeSet<Target>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("check");
    for t in targets {
        match t {
            Target::Source(n) => cmd.args(["--source", &n]),
            Target::Sink(n) => cmd.args(["--sink", &n]),
            Target::Video(p) => cmd.args(["--video", &p]),
        };
    }
    match cmd.stdin(Stdio::null()).spawn() {
        // Recogemos el hijo en un hilo para no dejar zombis.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("devcheck: no pude abrir la ventana: {e}"),
    }
}

fn notify(title: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args([
            "-a",
            "Chequeo de dispositivos",
            "-i",
            "devcheck",
            title,
            body,
        ])
        .stdout(Stdio::null())
        .status();
}

// ───────────────────────── Cámaras (udev) ─────────────────────────

fn spawn_udev(tx: Sender<Ev>) {
    std::thread::spawn(move || {
        let socket = match udev::MonitorBuilder::new()
            .and_then(|b| b.match_subsystem("video4linux"))
            .and_then(|b| b.listen())
        {
            Ok(s) => s,
            Err(e) => {
                eprintln!("devcheck: udev no disponible: {e}");
                return;
            }
        };
        // nodo → nombre, para avisar al desconectar
        let mut names: HashMap<String, String> = HashMap::new();
        for p in crate::video::list_cameras() {
            if let Ok(i) = crate::video::info(&p) {
                names.insert(p, i.name);
            }
        }
        let fd = socket.as_raw_fd();
        loop {
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            if unsafe { libc::poll(&mut pfd, 1, -1) } <= 0 {
                continue;
            }
            for ev in socket.iter() {
                let Some(node) = ev.devnode().map(|p| p.to_string_lossy().into_owned()) else {
                    continue;
                };
                let is_cap = ev
                    .property_value("ID_V4L_CAPABILITIES")
                    .map(|v| v.to_string_lossy().contains(":capture:"))
                    .unwrap_or(false);
                match ev.event_type() {
                    udev::EventType::Add if is_cap => {
                        let name = ev
                            .property_value("ID_V4L_PRODUCT")
                            .map(|v| {
                                v.to_string_lossy()
                                    .split(':')
                                    .next()
                                    .unwrap_or("")
                                    .trim()
                                    .to_string()
                            })
                            .unwrap_or_else(|| node.clone());
                        names.insert(node.clone(), name);
                        let _ = tx.send(Ev::Added(Target::Video(node)));
                    }
                    udev::EventType::Remove => {
                        if let Some(n) = names.remove(&node) {
                            let _ = tx.send(Ev::Removed(format!("🎥 {n}")));
                        }
                    }
                    _ => {}
                }
            }
        }
    });
}

// ───────────────────────── Audio (PipeWire vía pactl subscribe) ─────────────────────────

fn spawn_pipewire(tx: Sender<Ev>) {
    std::thread::spawn(move || {
        loop {
            // índice → (tipo, nombre, descripción) de los nodos de hardware conocidos
            let mut known: HashMap<(Kind, u64), (String, String)> = HashMap::new();
            let snapshot = |known: &mut HashMap<(Kind, u64), (String, String)>| {
                for k in [Kind::Source, Kind::Sink] {
                    for n in audio::list(k) {
                        known.entry((k, n.index)).or_insert((n.name, n.description));
                    }
                }
            };
            snapshot(&mut known);
            let Ok(mut child) = Command::new("pactl")
                .arg("subscribe")
                .env("LC_ALL", "C.UTF-8")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                std::thread::sleep(Duration::from_secs(3));
                continue;
            };
            // Tras (re)conectar con PipeWire ignoramos la avalancha inicial de nodos.
            let quiet_until = Instant::now() + Duration::from_secs(4);
            let reader = BufReader::new(child.stdout.take().unwrap());
            for line in reader.lines().map_while(Result::ok) {
                // Event 'new' on source #123
                let mut it = line.split('\'');
                let (Some(_), Some(action), Some(rest)) = (it.next(), it.next(), it.next()) else {
                    continue;
                };
                let kind = if rest.contains(" on source #") {
                    Kind::Source
                } else if rest.contains(" on sink #") {
                    Kind::Sink
                } else {
                    continue;
                };
                let Some(idx) = rest
                    .rsplit('#')
                    .next()
                    .and_then(|s| s.trim().parse::<u64>().ok())
                else {
                    continue;
                };
                match action {
                    "new" => {
                        if known.contains_key(&(kind, idx)) {
                            continue;
                        }
                        // Solo nodos de hardware reales (ALSA / Bluetooth).
                        let Some(n) = audio::list(kind).into_iter().find(|n| n.index == idx) else {
                            continue;
                        };
                        known.insert((kind, idx), (n.name.clone(), n.description.clone()));
                        if Instant::now() < quiet_until {
                            continue;
                        }
                        let t = match kind {
                            Kind::Source => Target::Source(n.name),
                            Kind::Sink => Target::Sink(n.name),
                        };
                        let _ = tx.send(Ev::Added(t));
                    }
                    "remove" => {
                        if let Some((_, desc)) = known.remove(&(kind, idx)) {
                            let icon = if kind == Kind::Source {
                                "🎙️" // glifos-ok: va a notify-send (fuentes del sistema)
                            } else {
                                "🔊"
                            };
                            let _ = tx.send(Ev::Removed(format!("{icon} {desc}")));
                        }
                    }
                    _ => {}
                }
            }
            let _ = child.wait();
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}
