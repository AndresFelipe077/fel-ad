#!/usr/bin/env bash
# Desinstala fel-ad y devcheck del usuario actual (no toca tus servicios ni datos).
set -uo pipefail
systemctl --user disable --now devcheck.service 2>/dev/null
rm -f "$HOME/.config/systemd/user/devcheck.service"
systemctl --user daemon-reload
systemctl --user stop fel-ad-tablet-audio.service 2>/dev/null
rm -f "$HOME/.config/fel-ad/tablet-audio" "$HOME/.config/fel-ad/tablet-sink"
rm -f "$HOME/.local/bin/fel-ad" "$HOME/.local/bin/devcheck"
rm -f "$HOME/.local/share/applications/fel-ad.desktop" "$HOME/.local/share/applications/devcheck.desktop"
find "$HOME/.local/share/icons/hicolor" \( -name 'fel-ad.png' -o -name 'fel-ad.svg' -o -name 'devcheck.png' -o -name 'devcheck.svg' \) -delete 2>/dev/null
# La carpeta de reglas solo la lee root: se mira la marca que deja la app.
if [[ -f /etc/fel-ad/sin-contrasena || -f /etc/polkit-1/rules.d/49-fel-ad.rules ]]; then
  echo "Quitando la regla «sin contraseña» (pide tu contraseña)…"
  pkexec /bin/sh -c 'rm -f /etc/polkit-1/rules.d/49-fel-ad.rules /etc/fel-ad/sin-contrasena; rmdir /etc/fel-ad 2>/dev/null; true'
fi
echo "✓ Desinstalado."
