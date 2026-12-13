#!/usr/bin/env bash
# Desinstala fel-ad y devcheck del usuario actual (no toca tus servicios ni datos).
set -uo pipefail
systemctl --user disable --now devcheck.service 2>/dev/null
rm -f "$HOME/.config/systemd/user/devcheck.service"
systemctl --user daemon-reload
rm -f "$HOME/.local/bin/fel-ad" "$HOME/.local/bin/devcheck"
rm -f "$HOME/.local/share/applications/fel-ad.desktop" "$HOME/.local/share/applications/devcheck.desktop"
if [[ -f /etc/polkit-1/rules.d/49-fel-ad.rules ]]; then
  echo "Quitando la regla «sin contraseña» (pide tu contraseña)…"
  pkexec rm -f /etc/polkit-1/rules.d/49-fel-ad.rules
fi
echo "✓ Desinstalado."
