#!/bin/sh
# Rebuilds src/assets/fonts/nunito-latin.woff2 from Nunito[wght].ttf of google/fonts (ofl/nunito, SIL OFL 1.1):
#   tools/font-subset.sh /path/to/Nunito[wght].ttf
# Needs fonttools and brotli (pip install fonttools brotli). Keeps weights 400 to 800 and the Latin characters the page
# uses; copy OFL.txt from the same google/fonts folder next to the font when the version changes.
set -eu
src=$1
out=$(dirname "$0")/../src/assets/fonts/nunito-latin.woff2
tmp=$(mktemp -d)
python3 -m fontTools.varLib.instancer "$src" wght=400:800 -o "$tmp/nunito.ttf" -q
pyftsubset "$tmp/nunito.ttf" \
  --unicodes="U+0020-007E,U+00A0-00FF,U+2013-2014,U+2018-201D,U+2022,U+2026,U+2032-2033,U+2039-203A,U+20AC,U+2122,U+2190-2193" \
  --layout-features="kern,liga,calt,ccmp,locl,mark,mkmk,tnum,lnum" --flavor=woff2 --output-file="$out"
rm -rf "$tmp"
echo "wrote $out"
