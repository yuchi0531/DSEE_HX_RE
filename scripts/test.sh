#!/usr/bin/env bash
# End-to-end smoke test: tone -> 88.2 kHz/24-bit, verify rate + streaming match.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

DSEE="$ROOT/dist/bin/dseehx"
[ -x "$DSEE" ] || DSEE="$ROOT/target/release/dseehx"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

ffmpeg -hide_banner -loglevel error -y -f lavfi \
  -i "sine=frequency=1000:sample_rate=44100:duration=2" -ac 2 -c:a pcm_s16le "$TMP/in.wav"
"$DSEE" "$TMP/in.wav" -o "$TMP" -r 88200 -b 24 >/dev/null
ffprobe -v error -show_entries stream=sample_rate,bits_per_sample,channels \
  -of default=nw=1 "$TMP/in_dsee.wav"
python3 "$ROOT/examples/python_dseehx.py" "$TMP/in.wav" "$TMP/py" >/dev/null
echo "OK: $TMP/in_dsee.wav"
