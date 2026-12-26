//! Tablet como segunda pantalla por WiFi: pantalla virtual (EDID forzado en un puerto de
//! vídeo libre) + Sunshine en el PC + Moonlight en la tablet.

use crate::sys;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Perfil del monitor simulado: 1280x720 a 60 Hz.
const EDID: &[u8; 128] = include_bytes!("../../../assets/tablet/edid-1280x720.bin");
const UNIT: &str = "app-dev.lizardbyte.app.Sunshine.service";
const DRM: &str = "/sys/class/drm";

#[derive(Clone, Default)]
pub struct State {
    /// Sunshine instalado con su servicio de usuario.
    pub installed: bool,
    /// Puerto donde está la pantalla virtual, si está encendida (p. ej. «DP-1»).
    pub screen: Option<String>,
    /// Hay algún puerto libre donde crearla.
    pub free_port: bool,
    pub running: bool,
    /// Hay una tablet recibiendo imagen ahora mismo.
    pub streaming: bool,
    pub devices: Vec<String>,
    pub host: String,
    pub ip: Option<String>,
    /// Frecuencia del WiFi en MHz (None = por cable o sin WiFi).
    pub wifi_mhz: Option<u32>,
    /// El sonido suena en el PC (lo real si hay tablet conectada; si no, lo elegido).
    pub audio_pc: bool,
    /// Para enviar el sonido hay que reconectar una vez (Sunshine arrancó sin audio).
    pub audio_reconnect: bool,
    pub cosmic_settings: bool,
}

impl State {
    pub fn on(&self) -> bool {
        self.screen.is_some() && self.running
    }
}

/// Puerto de vídeo: `card` es el número de tarjeta y `name` el nombre («DP-1»).
#[derive(Clone, Debug, PartialEq)]
struct Port {
    card: u32,
    name: String,
}

impl Port {
    /// "card0-DP-1" → Port. Solo acepta nombres simples: acaban en un script de root.
    fn parse(dir: &str) -> Option<Port> {
        let (card, name) = dir.strip_prefix("card")?.split_once('-')?;
        let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        ok.then_some(Port {
            card: card.parse().ok()?,
            name: name.into(),
        })
    }

    fn dir(&self) -> PathBuf {
        Path::new(DRM).join(format!("card{}-{}", self.card, self.name))
    }
}

fn ports() -> Vec<Port> {
    let mut v: Vec<Port> = std::fs::read_dir(DRM)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Port::parse(&e.file_name().to_string_lossy()))
        .collect();
    v.sort_by(|a, b| (a.card, &a.name).cmp(&(b.card, &b.name)));
    v
}

/// La pantalla virtual se reconoce por su EDID: nunca se confunde con un monitor real.
fn virtual_port(ports: &[Port]) -> Option<Port> {
    ports
        .iter()
        .find(|p| {
            std::fs::read(p.dir().join("edid")).is_ok_and(|e| e == EDID)
                && std::fs::read_to_string(p.dir().join("status"))
                    .is_ok_and(|s| s.trim() == "connected")
        })
        .cloned()
}

fn free_port(ports: &[Port]) -> Option<Port> {
    ports
        .iter()
        .filter(|p| p.name.starts_with("DP-") || p.name.starts_with("HDMI-"))
        .find(|p| {
            std::fs::read_to_string(p.dir().join("status"))
                .is_ok_and(|s| s.trim() == "disconnected")
        })
        .cloned()
}

fn conf_dir() -> PathBuf {
    sys::home().join(".config/sunshine")
}

fn read_conf_file(name: &str) -> String {
    std::fs::read(conf_dir().join(name))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// Valor de una clave en sunshine.conf.
fn conf_get<'a>(txt: &'a str, key: &str) -> Option<&'a str> {
    txt.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then_some(v.trim())
    })
}

/// Cambia (o añade) una clave sin tocar el resto del archivo.
fn conf_set(txt: &str, key: &str, val: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for l in txt.lines() {
        if l.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if !done {
                out += &format!("{key} = {val}\n");
            }
            done = true;
        } else {
            out += l;
            out.push('\n');
        }
    }
    if !done {
        out += &format!("{key} = {val}\n");
    }
    out
}

/// Guarda cambios en sunshine.conf, con copia .bak del archivo original.
fn save_conf(changes: &[(&str, &str)]) -> Result<(), String> {
    let path = conf_dir().join("sunshine.conf");
    let old = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("No pude leer sunshine.conf: {e}")),
    };
    let new = changes
        .iter()
        .fold(old.clone(), |t, (k, v)| conf_set(&t, k, v));
    if new == old {
        return Ok(());
    }
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(conf_dir())?;
        let bak = conf_dir().join("sunshine.conf.bak");
        if path.exists() && !bak.exists() {
            std::fs::copy(&path, bak)?;
        }
        std::fs::write(&path, new)
    };
    write().map_err(|e| format!("No pude guardar sunshine.conf: {e}"))
}

/// ¿Hay un cliente conectado? Lo dice la última línea «CLIENT …» del registro.
fn log_streaming(log: &str) -> bool {
    log.lines()
        .rev()
        .find_map(|l| {
            if l.ends_with("CLIENT CONNECTED") {
                Some(true)
            } else if l.ends_with("CLIENT DISCONNECTED") {
                Some(false)
            } else {
                None
            }
        })
        .unwrap_or(false)
}

/// Número que Sunshine da a un puerto: «Monitor 1 is DP-1: …» → 1.
fn log_monitor(log: &str, port: &str) -> Option<u32> {
    log.lines().rev().find_map(|l| {
        let (n, rest) = l.split_once("Info: Monitor ")?.1.split_once(" is ")?;
        (rest.split(':').next()? == port).then(|| n.parse().ok())?
    })
}

/// Nombres de los dispositivos emparejados (de sunshine_state.json).
fn parse_devices(json: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    v["root"]["named_devices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d["name"].as_str())
        .map(|n| if n.is_empty() { "Sin nombre" } else { n }.to_string())
        .collect()
}

/// (red local, IP del PC) de «192.168.1.0/24 proto kernel scope link src 192.168.1.5 …».
fn parse_net(routes: &str) -> Option<(String, String)> {
    routes.lines().find_map(|l| {
        let t: Vec<&str> = l.split_whitespace().collect();
        let (addr, bits) = t.first()?.split_once('/')?;
        addr.parse::<std::net::Ipv4Addr>().ok()?;
        bits.parse::<u8>().ok().filter(|b| *b <= 32)?;
        let src = t.get(t.iter().position(|x| *x == "src")? + 1)?;
        src.parse::<std::net::Ipv4Addr>().ok()?;
        Some((t[0].to_string(), src.to_string()))
    })
}

fn local_net() -> Option<(String, String)> {
    let def = sys::run("ip", &["-4", "route", "show", "default"])?;
    let mut it = def.split_whitespace().skip_while(|t| *t != "dev");
    let dev = it.nth(1)?;
    parse_net(&sys::run(
        "ip",
        &["-4", "route", "show", "dev", dev, "scope", "link"],
    )?)
}

/// Frecuencia de la red en uso: línea «*:2432 MHz» de nmcli.
fn parse_wifi(out: &str) -> Option<u32> {
    out.lines()
        .find_map(|l| l.strip_prefix("*:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn running() -> bool {
    sys::run("systemctl", &["--user", "is-active", UNIT]).is_some() || sys::proc_running("sunshine")
}

pub fn read() -> State {
    let ports = ports();
    let running = running();
    let log = read_conf_file("sunshine.log");
    let streaming = running && log_streaming(&log);
    let audio_off = running && log_audio_off(&log);
    State {
        installed: sys::has("sunshine")
            && sys::run("systemctl", &["--user", "cat", UNIT]).is_some(),
        screen: virtual_port(&ports).map(|p| p.name),
        free_port: free_port(&ports).is_some(),
        running,
        streaming,
        devices: parse_devices(&read_conf_file("sunshine_state.json")),
        host: std::fs::read_to_string("/etc/hostname")
            .unwrap_or_default()
            .trim()
            .to_string(),
        ip: local_net().map(|n| n.1),
        wifi_mhz: sys::run(
            "nmcli",
            &[
                "-t",
                "-f",
                "IN-USE,FREQ",
                "dev",
                "wifi",
                "list",
                "--rescan",
                "no",
            ],
        )
        .and_then(|o| parse_wifi(&o)),
        audio_pc: if streaming {
            audio_off || !is_tablet_sink(&default_sink())
        } else {
            wants_pc()
        },
        audio_reconnect: audio_off,
        cosmic_settings: sys::has("cosmic-settings"),
    }
}

/// Script de root que enciende la pantalla y abre el firewall solo a la red local.
fn script_on(p: &Port, net: Option<&str>) -> String {
    let (card, name) = (p.card, &p.name);
    let edid: String = EDID.iter().map(|b| format!("\\{b:03o}")).collect();
    let mut s = format!(
        "set -e\n\
         D=/sys/kernel/debug/dri/{card}/{name}/edid_override\n\
         S={DRM}/card{card}-{name}/status\n\
         [ -e \"$D\" ] || {{ echo 'Tu gráfica no permite crear una pantalla virtual' >&2; exit 1; }}\n\
         printf '{edid}' > \"$D\"\n\
         echo on > \"$S\"\n\
         udevadm trigger --action=change {DRM}/card{card}\n"
    );
    if let Some(net) = net {
        s += &format!(
            "if command -v ufw >/dev/null && ufw status | grep -q '^Status: active'; then\n\
             ufw allow from {net} to any port 47984,47989,48010 proto tcp comment 'Sunshine tablet' >/dev/null\n\
             ufw allow from {net} to any port 47998:48000 proto udp comment 'Sunshine tablet' >/dev/null\n\
             fi\n"
        );
    }
    s
}

fn script_off(p: &Port) -> String {
    let (card, name) = (p.card, &p.name);
    format!(
        "set -e\n\
         D=/sys/kernel/debug/dri/{card}/{name}/edid_override\n\
         S={DRM}/card{card}-{name}/status\n\
         echo off > \"$S\"\n\
         udevadm trigger --action=change {DRM}/card{card}\n\
         sleep 1\n\
         printf reset > \"$D\"\n\
         echo detect > \"$S\"\n\
         udevadm trigger --action=change {DRM}/card{card}\n"
    )
}

fn wait<T>(secs: u64, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(x) = f() {
            return Some(x);
        }
        if Instant::now() > end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn stop_sunshine() -> Result<(), String> {
    sys::run_ok("systemctl", &["--user", "stop", UNIT])?;
    if sys::proc_running("sunshine") {
        // Abierto a mano, fuera de su servicio: se cierra con SIGTERM.
        let _ = sys::run("pkill", &["-TERM", "-x", "sunshine"]);
        wait(8, || (!sys::proc_running("sunshine")).then_some(()))
            .ok_or("Sunshine no se cerró. Ciérralo desde su icono y prueba otra vez.")?;
    }
    Ok(())
}

/// Reinicia Sunshine y, si se indica un puerto, espera a que lo detecte y devuelve su número.
fn restart_sunshine(port: Option<&str>) -> Result<Option<u32>, String> {
    stop_sunshine()?;
    // La primera línea lleva la hora de inicio: distingue el registro nuevo del anterior.
    let first = |log: &str| log.lines().next().unwrap_or("").to_string();
    let before = first(&read_conf_file("sunshine.log"));
    let _ = sys::run("systemctl", &["--user", "reset-failed", UNIT]);
    sys::run_ok("systemctl", &["--user", "start", UNIT])?;
    let Some(port) = port else { return Ok(None) };
    Ok(wait(20, || {
        let log = read_conf_file("sunshine.log");
        (first(&log) != before)
            .then(|| log_monitor(&log, port))
            .flatten()
    }))
}

fn default_sink() -> String {
    sys::run("pactl", &["get-default-sink"])
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn is_tablet_sink(name: &str) -> bool {
    name.starts_with("sink-sunshine")
}

/// Preferencias propias: `audio` (pc | tablet) y `sink` (última salida real del PC).
fn pref(name: &str) -> Option<String> {
    let p = sys::home().join(".config/fel-ad").join(name);
    Some(std::fs::read_to_string(p).ok()?.trim().to_string())
}

fn set_pref(name: &str, val: &str) -> Result<(), String> {
    let dir = sys::home().join(".config/fel-ad");
    std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(dir.join(name), val))
        .map_err(|e| format!("No pude guardar la preferencia: {e}"))
}

/// ¿Quiere el usuario el sonido en el PC? Si nunca eligió, según sunshine.conf.
fn wants_pc() -> bool {
    match pref("tablet-audio") {
        Some(v) => v == "pc",
        None => conf_get(&read_conf_file("sunshine.conf"), "stream_audio") == Some("disabled"),
    }
}

/// Recuerda los parlantes en uso para poder volver a ellos.
fn remember_sink() {
    let cur = default_sink();
    if !cur.is_empty() && !is_tablet_sink(&cur) {
        let _ = set_pref("tablet-sink", &cur);
    }
}

/// Si el sonido está en la salida de Sunshine, lo devuelve a los parlantes.
fn restore_audio() -> Result<(), String> {
    if !is_tablet_sink(&default_sink()) {
        return Ok(());
    }
    let sinks = sys::run("pactl", &["list", "short", "sinks"]).unwrap_or_default();
    let s = pick_sink(&sinks, pref("tablet-sink").as_deref())
        .ok_or("No encontré los parlantes del PC")?;
    sys::run_ok("pactl", &["set-default-sink", s])
}

const WATCHER: &str = "fel-ad-tablet-audio.service";

/// Lanza el vigilante de audio (`fel-ad --tablet-audio`) atado a Sunshine: termina con él.
fn start_watcher() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Si se actualizó la app estando abierta, Linux añade « (deleted)» a la ruta.
    let exe = exe.to_string_lossy();
    let exe = exe.trim_end_matches(" (deleted)");
    let _ = sys::run("systemctl", &["--user", "stop", WATCHER]);
    sys::run_ok(
        "systemd-run",
        &[
            "--user",
            "--quiet",
            "--collect",
            &format!("--unit={WATCHER}"),
            &format!("--property=BindsTo={UNIT}"),
            &format!("--property=After={UNIT}"),
            exe,
            "--tablet-audio",
        ],
    )
}

/// Vigilante: al conectar la tablet, Sunshine se lleva el sonido. Si el usuario lo quiere
/// en el PC, lo devuelve al momento. Espera eventos de PipeWire, sin gastar CPU.
pub fn watch_audio() {
    use std::io::BufRead;
    let fix = || {
        if wants_pc() {
            let _ = restore_audio();
        }
    };
    loop {
        let child = std::process::Command::new("pactl")
            .arg("subscribe")
            .env("LC_ALL", "C.UTF-8")
            .stdout(std::process::Stdio::piped())
            .spawn();
        if let Ok(mut c) = child {
            fix();
            if let Some(out) = c.stdout.take() {
                for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    if l.contains(" on server") || l.contains("'new' on sink #") {
                        fix();
                    }
                }
            }
            let _ = c.wait();
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Sunshine arrancó sin audio (ajuste antiguo): hay que reiniciarlo para poder enviarlo.
fn log_audio_off(log: &str) -> bool {
    log.lines()
        .any(|l| l.ends_with("config: 'stream_audio' = disabled"))
}

/// Salida de la que Sunshine está grabando: «Setting default sink to: [sink-sunshine-…]».
fn log_sink(log: &str) -> Option<&str> {
    log.lines().rev().find_map(|l| {
        let s = l
            .split_once("Setting default sink to: [")?
            .1
            .strip_suffix(']')?;
        is_tablet_sink(s).then_some(s)
    })
}

/// Salida del PC: la última usada si sigue ahí; si no, la analógica o la primera real.
fn pick_sink<'a>(sinks: &'a str, last: Option<&str>) -> Option<&'a str> {
    let real = || {
        sinks
            .lines()
            .filter_map(|l| l.split_whitespace().nth(1))
            .filter(|n| !is_tablet_sink(n))
    };
    real()
        .find(|n| Some(*n) == last)
        .or_else(|| real().find(|n| n.contains("analog")))
        .or_else(|| real().next())
}

/// Enciende todo: pantalla virtual, firewall y Sunshine enviando esa pantalla.
pub fn turn_on() -> Result<String, String> {
    let ports = ports();
    let port = match virtual_port(&ports) {
        Some(p) => p, // ya estaba encendida: no hace falta contraseña
        None => {
            let p = free_port(&ports).ok_or("No hay ningún puerto de vídeo libre")?;
            let net = local_net().map(|n| n.0);
            sys::as_root(&script_on(&p, net.as_deref()))?;
            wait(6, || {
                std::fs::read_to_string(p.dir().join("enabled"))
                    .is_ok_and(|s| s.trim() == "enabled")
                    .then_some(())
            })
            .ok_or("El escritorio no activó la pantalla. Revísala en Configuración, Pantallas.")?;
            p
        }
    };
    // Sunshine envía audio siempre; dónde suena se decide con la salida de Linux.
    remember_sink();
    set_pref("tablet-audio", if wants_pc() { "pc" } else { "tablet" })?;
    save_conf(&[("stream_audio", "enabled")])?;
    let n = restart_sunshine(Some(&port.name))?
        .ok_or("Sunshine no detectó la pantalla virtual. Apaga y vuelve a encender.")?
        .to_string();
    if conf_get(&read_conf_file("sunshine.conf"), "output_name") != Some(&n) {
        save_conf(&[("output_name", &n)])?;
        restart_sunshine(Some(&port.name))?;
    }
    start_watcher()?;
    Ok("Listo: abre Moonlight en la tablet".into())
}

/// Apaga Sunshine y quita la pantalla virtual.
pub fn turn_off() -> Result<String, String> {
    // Primero lo que pide contraseña: si se cancela, no cambia nada.
    if let Some(p) = virtual_port(&ports()) {
        sys::as_root(&script_off(&p))?;
    }
    stop_sunshine()?;
    restore_audio()?;
    Ok("Pantalla de la tablet apagada".into())
}

/// Elige dónde suena el audio cambiando la salida de Linux: la conexión no se corta.
pub fn set_audio(pc: bool) -> Result<String, String> {
    remember_sink();
    set_pref("tablet-audio", if pc { "pc" } else { "tablet" })?;
    let on = running();
    if pc {
        if on {
            start_watcher()?;
        }
        restore_audio()?;
        return Ok("El sonido se queda en el PC".into());
    }
    let log = read_conf_file("sunshine.log");
    if on && log_audio_off(&log) {
        // Solo la primera vez, viniendo del ajuste antiguo.
        save_conf(&[("stream_audio", "enabled")])?;
        restart_sunshine(None)?;
        start_watcher()?;
        return Ok("Vuelve a entrar desde Moonlight (solo esta vez)".into());
    }
    if on && log_streaming(&log) {
        let sink = log_sink(&log).unwrap_or("sink-sunshine-stereo");
        sys::run_ok("pactl", &["set-default-sink", sink])?;
        return Ok("El sonido suena en la tablet".into());
    }
    save_conf(&[("stream_audio", "enabled")])?;
    Ok("El sonido irá a la tablet al conectarla".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "[2026-12-26 16:07:47.431]: Info: Sunshine version: 2026.516
[2026-12-26 16:07:47.455]: Info: Monitor 0 is HDMI-A-1: PNP(SLN) - HDMI - HDMI-A-1
[2026-12-26 16:07:47.455]: Info: Monitor 1 is DP-1: Todos Data System AB - Lenovo Tab - DP-1
[2026-12-26 16:13:32.153]: Info: CLIENT CONNECTED
[2026-12-26 16:13:32.617]: Info: Setting default sink to: [sink-sunshine-stereo]";

    #[test]
    fn registro_de_sunshine() {
        assert_eq!(log_monitor(LOG, "DP-1"), Some(1));
        assert_eq!(log_monitor(LOG, "HDMI-A-1"), Some(0));
        assert_eq!(log_monitor(LOG, "DP-2"), None);
        assert!(log_streaming(LOG));
        assert!(!log_streaming(&format!(
            "{LOG}\n[x]: Info: CLIENT DISCONNECTED"
        )));
        assert!(!log_streaming(""));
        assert_eq!(log_sink(LOG), Some("sink-sunshine-stereo"));
        assert_eq!(
            log_sink("x: Setting default sink to: [alsa_output.a]"),
            None
        );
        assert!(!log_audio_off(LOG));
        assert!(log_audio_off(
            "[x]: Info: config: 'stream_audio' = disabled"
        ));
    }

    #[test]
    fn configuracion() {
        let t = "locale = es\n\noutput_name = 0\n";
        let n = conf_set(t, "output_name", "1");
        assert_eq!(n, "locale = es\n\noutput_name = 1\n");
        let n = conf_set(&n, "stream_audio", "disabled");
        assert_eq!(conf_get(&n, "stream_audio"), Some("disabled"));
        assert_eq!(conf_get(&n, "locale"), Some("es"));
        assert_eq!(conf_get(&n, "nada"), None);
    }

    #[test]
    fn dispositivos() {
        let j = r#"{"username":"x","root":{"named_devices":[{"name":"tablet","cert":"c"},{"name":""}]}}"#;
        assert_eq!(parse_devices(j), ["tablet", "Sin nombre"]);
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn red_y_wifi() {
        let r = "default via 192.168.1.1 dev wlan0\n192.168.1.0/24 proto kernel scope link src 192.168.1.5 metric 600";
        assert_eq!(
            parse_net(r),
            Some(("192.168.1.0/24".into(), "192.168.1.5".into()))
        );
        assert_eq!(parse_net("$(rm)/24 src 1.1.1.1"), None);
        assert_eq!(parse_wifi(" :5180 MHz\n*:2432 MHz"), Some(2432));
        assert_eq!(parse_wifi(""), None);
    }

    #[test]
    fn salidas_de_sonido() {
        let s = "57\talsa_output.pci.hdmi-stereo\tPipeWire\n58\talsa_output.pci.analog-stereo\tPipeWire\n1588\tsink-sunshine-stereo\tPipeWire";
        let hdmi = "alsa_output.pci.hdmi-stereo";
        let analog = "alsa_output.pci.analog-stereo";
        assert_eq!(pick_sink(s, None), Some(analog));
        assert_eq!(pick_sink(s, Some(hdmi)), Some(hdmi));
        assert_eq!(pick_sink(s, Some("desconectada")), Some(analog));
        assert_eq!(pick_sink("9\tsink-sunshine-stereo\tx", None), None);
    }

    #[test]
    fn puertos() {
        assert_eq!(
            Port::parse("card0-HDMI-A-1"),
            Some(Port {
                card: 0,
                name: "HDMI-A-1".into()
            })
        );
        assert_eq!(Port::parse("card0"), None);
        assert_eq!(Port::parse("card0-DP;x"), None);
    }

    /// Los scripts de root son sh válido y el EDID llega intacto (no se ejecutan).
    #[test]
    fn scripts_de_root() {
        let p = Port::parse("card0-DP-1").unwrap();
        let on = script_on(&p, Some("192.168.1.0/24"));
        for s in [&on, &script_off(&p)] {
            sys::run_ok("sh", &["-n", "-c", s]).unwrap();
        }
        let line = on.lines().find(|l| l.starts_with("printf")).unwrap();
        let out = std::process::Command::new("sh")
            .args(["-c", line.split(" > ").next().unwrap()])
            .output()
            .unwrap();
        assert_eq!(out.stdout, EDID);
        assert_eq!(EDID.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0);
    }
}
