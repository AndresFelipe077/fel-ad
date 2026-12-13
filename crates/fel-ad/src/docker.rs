//! Docker: contenedores agrupados por proyecto (compose / Supabase) con control individual.

use crate::sys;
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct Container {
    pub id: String,
    pub short: String,
    pub image: String,
    pub running: bool,
    pub mem: u64,
}

#[derive(Clone)]
pub struct Group {
    pub key: String,
    pub title: String,
    pub items: Vec<Container>,
}

impl Group {
    pub fn running(&self) -> usize {
        self.items.iter().filter(|c| c.running).count()
    }
    pub fn mem(&self) -> u64 {
        self.items.iter().map(|c| c.mem).sum()
    }
}

/// ¿Está el motor de Docker en marcha? (No llamamos a `docker` si no lo está:
/// con activación por socket, cualquier comando lo arrancaría.)
pub fn daemon_active() -> bool {
    sys::run("systemctl", &["is-active", "docker.service"])
        .map(|s| s.trim() == "active")
        .unwrap_or(false)
}

pub fn installed() -> bool {
    sys::has("docker")
}

fn label(labels: &str, key: &str) -> Option<String> {
    labels
        .split(',')
        .find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn cgroup_mem(id: &str) -> u64 {
    for p in [
        format!("/sys/fs/cgroup/system.slice/docker-{id}.scope/memory.current"),
        format!("/sys/fs/cgroup/docker/{id}/memory.current"),
    ] {
        if let Some(v) = std::fs::read_to_string(p)
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            return v;
        }
    }
    0
}

pub fn groups() -> Vec<Group> {
    let out = sys::run(
        "docker",
        &["ps", "-a", "--no-trunc", "--format", "{{json .}}"],
    )
    .unwrap_or_default();
    let mut map: BTreeMap<String, Group> = BTreeMap::new();
    for line in out.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let (id, name, labels) = (s("ID"), s("Names"), s("Labels"));
        let running = s("State") == "running";
        let supa = label(&labels, "com.supabase.cli.project");
        let compose = label(&labels, "com.docker.compose.project");
        let (key, title, short) = if let Some(p) = &supa {
            let short = name
                .strip_prefix("supabase_")
                .and_then(|n| n.strip_suffix(&format!("_{p}")))
                .unwrap_or(&name)
                .replace('_', "-");
            (format!("supabase:{p}"), format!("Supabase · {p}"), short)
        } else if let Some(p) = &compose {
            (format!("compose:{p}"), p.clone(), name.clone())
        } else {
            (format!("solo:{name}"), name.clone(), name.clone())
        };
        let mem = if running { cgroup_mem(&id) } else { 0 };
        let image = s("Image");
        let image = image.rsplit('/').next().unwrap_or(&image).to_string();
        map.entry(key.clone())
            .or_insert_with(|| Group {
                key,
                title,
                items: vec![],
            })
            .items
            .push(Container {
                id,
                short,
                image,
                running,
                mem,
            });
    }
    let mut v: Vec<Group> = map.into_values().collect();
    for g in &mut v {
        g.items.sort_by(|a, b| a.short.cmp(&b.short));
    }
    // Primero los grupos con más contenedores (stacks), luego los sueltos.
    v.sort_by(|a, b| {
        b.items
            .len()
            .cmp(&a.items.len())
            .then(a.title.cmp(&b.title))
    });
    v
}

pub fn start(ids: &[String]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut args = vec!["start"];
    args.extend(ids.iter().map(String::as_str));
    sys::run_ok("docker", &args)
}

pub fn stop(ids: &[String]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut args = vec!["stop", "-t", "8"];
    args.extend(ids.iter().map(String::as_str));
    sys::run_ok("docker", &args)
}
