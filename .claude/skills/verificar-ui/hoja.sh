#!/bin/sh
# Junta las capturas de target/capturas en hojas de contacto para revisarlas de un vistazo.
# Uso: hoja.sh [carpeta_salida]   (por defecto: target/capturas/hojas)
# Crea una hoja por ancho (400, 720) con todas las pestañas, y una por pestaña a 1600 px.
set -e
cd "$(git rev-parse --show-toplevel)/target/capturas"
out=${1:-hojas}
mkdir -p "$out"
command -v convert >/dev/null || { echo "Falta ImageMagick (convert)"; exit 1; }
for w in 400 720; do
  files=$(ls ./*-"$w".png 2>/dev/null | sort)
  [ -n "$files" ] || continue
  # shellcheck disable=SC2086
  convert $files -bordercolor '#ff00ff' -border 2 +append "$out/todas-$w.png"
  echo "$PWD/$out/todas-$w.png"
done
for f in ./*-1600.png; do
  [ -e "$f" ] || continue
  convert "$f" -resize 1200x "$out/$(basename "$f")"
  echo "$PWD/$out/$(basename "$f")"
done
