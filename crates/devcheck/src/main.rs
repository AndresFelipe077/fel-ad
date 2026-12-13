//! devcheck — prueba automática de audio y cámaras al conectarlos.
//!
//!   devcheck                 chequeo manual (micro y salida predeterminados + cámaras)
//!   devcheck daemon          vigila conexiones en segundo plano (servicio systemd)
//!   devcheck check [--source N] [--sink N] [--video /dev/videoX]   (lo usa el daemon)

mod audio;
mod daemon;
mod ui;
mod video;

use daemon::Target;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("daemon") => daemon::run(),
        Some("check") => {
            let mut targets = vec![];
            let mut it = args[1..].iter();
            while let (Some(flag), Some(val)) = (it.next(), it.next()) {
                match flag.as_str() {
                    "--source" => targets.push(Target::Source(val.clone())),
                    "--sink" => targets.push(Target::Sink(val.clone())),
                    "--video" => targets.push(Target::Video(val.clone())),
                    _ => {}
                }
            }
            if !targets.is_empty() {
                let _ = ui::run(targets, true);
            }
        }
        Some("-h" | "--help") => {
            println!("devcheck [daemon | check --source N --sink N --video /dev/videoX]");
        }
        _ => {
            let mut targets = vec![];
            for k in [audio::Kind::Source, audio::Kind::Sink] {
                if let Some(n) = audio::list(k).into_iter().find(|n| n.is_default) {
                    targets.push(match k {
                        audio::Kind::Source => Target::Source(n.name),
                        audio::Kind::Sink => Target::Sink(n.name),
                    });
                }
            }
            targets.extend(video::list_cameras().into_iter().map(Target::Video));
            let _ = ui::run(targets, false);
        }
    }
}
