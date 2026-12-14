#!/bin/sh
# Dice qué caracteres de un texto NO puede dibujar fel-ad con sus fuentes incluidas
# (Ubuntu-Light, NotoEmoji-Regular y emoji-icon-font de egui 0.38).
# Uso: glifos.sh "🎤 ✔ ▸ → °C"
# Sin argumentos revisa todos los literales de texto de crates/*/src/*.rs
# (salvo líneas marcadas con «glifos-ok»).
set -e
root=$(git rev-parse --show-toplevel)
fonts=$(ls -d "$HOME"/.cargo/registry/src/*/epaint_default_fonts-0.38* 2>/dev/null | head -1)/fonts
[ -d "$fonts" ] || { echo "No encuentro epaint_default_fonts (compila una vez el proyecto)"; exit 1; }
command -v fc-query >/dev/null || { echo "Falta fc-query (fontconfig)"; exit 1; }
tmp=$(mktemp)
for f in Ubuntu-Light.ttf NotoEmoji-Regular.ttf emoji-icon-font.ttf; do
  fc-query --format '%{charset}\n' "$fonts/$f" >> "$tmp"
done
if [ $# -gt 0 ]; then text="$*"; else
  # Las líneas con «glifos-ok» se saltan (texto que no dibuja egui, p. ej. notify-send).
  text=$(grep -hv 'glifos-ok' "$root"/crates/*/src/*.rs | grep -v '^\s*//' | grep -o '"[^"]*"')
fi
printf '%s' "$text" | python3 -I -c '
import sys
ranges=[]
for line in open(sys.argv[1]):
    for p in line.split():
        a,_,b=p.partition("-"); ranges.append((int(a,16),int(b or a,16)))
ok=lambda c: c<128 or any(a<=c<=b for a,b in ranges)
bad=sorted({ch for ch in sys.stdin.read() if not ok(ord(ch)) and ch not in "️‍"})
if bad:
    print("Sin glifo en las fuentes incluidas:")
    for ch in bad: print(f"  {ch}  U+{ord(ch):04X}")
    sys.exit(1)
print("Todos los caracteres se pueden dibujar.")
' "$tmp"
rc=$?; rm -f "$tmp"; exit $rc
