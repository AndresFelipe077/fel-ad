#!/usr/bin/env bash
# Compila e instala Felpil Admin (fel-ad) y devcheck para el usuario actual.
#   ./install.sh               instala todo y activa el vigilante de dispositivos
#   ./install.sh --no-daemon   instala sin activar el vigilante de devcheck
set -euo pipefail
cd "$(dirname "$0")"

BINDIR="$HOME/.local/bin"
APPDIR="$HOME/.local/share/applications"
UNITDIR="$HOME/.config/systemd/user"
DAEMON=1
[[ "${1:-}" == "--no-daemon" ]] && DAEMON=0

need() { command -v "$1" >/dev/null 2>&1 || { echo "✕ Falta '$1'. $2"; exit 1; }; }
need cargo "Instala Rust: https://rustup.rs"
need pkg-config "sudo apt install pkg-config"
pkg-config --exists libudev || { echo "✕ Falta libudev. sudo apt install libudev-dev"; exit 1; }
ldconfig -p 2>/dev/null | grep -q 'libclang' || { echo "✕ Falta libclang (para compilar el soporte de cámaras). sudo apt install libclang-dev"; exit 1; }
for t in pactl parec amixer; do
  command -v "$t" >/dev/null || echo "⚠ Falta '$t' (devcheck lo usa): sudo apt install pulseaudio-utils alsa-utils"
done
command -v smartctl >/dev/null || echo "⚠ Falta smartctl (fel-ad lo usa para la salud de los discos): sudo apt install smartmontools"

echo "→ Compilando (release)…"
cargo build --release

echo "→ Instalando en $BINDIR"
mkdir -p "$BINDIR" "$APPDIR" "$UNITDIR"
install -m755 target/release/fel-ad "$BINDIR/fel-ad"
install -m755 target/release/devcheck "$BINDIR/devcheck"
for f in fel-ad devcheck; do
  sed "s|@BINDIR@|$BINDIR|g" "packaging/$f.desktop" > "$APPDIR/$f.desktop"
done
sed "s|@BINDIR@|$BINDIR|g" packaging/devcheck.service > "$UNITDIR/devcheck.service"

echo "→ Instalando íconos"
ICONDIR="$HOME/.local/share/icons/hicolor"
for f in fel-ad devcheck; do
  install -Dm644 "assets/icons/$f.svg" "$ICONDIR/scalable/apps/$f.svg"
  for d in assets/icons/png/*/; do
    size=$(basename "$d")
    install -Dm644 "$d$f.png" "$ICONDIR/$size/apps/$f.png"
  done
done
touch "$ICONDIR"
gtk-update-icon-cache -q -t "$ICONDIR" 2>/dev/null || true
systemctl --user daemon-reload

if [[ $DAEMON == 1 ]]; then
  systemctl --user enable devcheck.service >/dev/null 2>&1 || true
  systemctl --user restart devcheck.service
  echo "→ Vigilante de dispositivos activo (devcheck.service)"
fi
update-desktop-database "$APPDIR" >/dev/null 2>&1 || true
echo "✓ Listo. Busca «Felpil Admin» en el menú o ejecuta: fel-ad"
