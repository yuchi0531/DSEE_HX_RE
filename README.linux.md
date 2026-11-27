# DSEE HX on Linux

Linux build of the DSEE HX kernel in this repository, plus a CLI and a C ABI
shared library so other software can use it.

```text
dist/bin/dseehx          offline converter (any format ffmpeg can decode)
dist/lib/libdseehx.so    C ABI: offline conversion + realtime f32 streaming
dist/include/dseehx.h    header
```

Requires Rust (rustup), gcc and ffmpeg/ffprobe on `PATH`.

```bash
./scripts/build.sh
./scripts/test.sh
```

`rust-toolchain.toml` pins a Windows toolchain, so the build script exports
`RUSTUP_TOOLCHAIN=stable`.

## CLI

```bash
# 44.1 kHz MP3 -> 88.2 kHz / 24-bit WAV
dist/bin/dseehx song.mp3 -o out -b 24

# 4x (176.4 kHz), keep FLAC
dist/bin/dseehx album/*.flac -o out -r 176400 -b 24
```

| Option | Meaning |
|---|---|
| `-o, --out-dir DIR` | output directory (default: next to the input, `_dsee` suffix) |
| `-r, --rate HZ` | output rate; default 2x (44.1→88.2, 48→96, hi-res stays) |
| `-b, --bits N` | 16 / 24 / 32 (default 24) |
| `-l, --level N` | force F76 level 1..16 (default: automatic) |
| `--no-heq` | bypass HEQ |
| `--wav` | force WAV output |

Music Center folds every <=48 kHz source into the 44.1 or 48 kHz family first,
so the output rate must belong to that family:

| Input | Default | Allowed |
|---|---|---|
| 44.1 kHz family (44.1 / 22.05 / 11.025 …) | 88.2 kHz | 44.1 / 88.2 / 176.4 |
| 48 kHz family (48 / 32 / 24 / 16 / 12 / 8) | 96 kHz | 48 / 96 / 192 |
| 88.2 / 96 kHz and above | same rate (HEQ only) | same / 2x |

## C ABI

```c
#include "dseehx.h"

char err[512];
dseehx_convert("in.flac", "out.flac", 88200, 24, 1, err, sizeof err);
```

```bash
cc examples/convert.c -Iinclude -Ldist/lib -ldseehx \
   -Wl,-rpath,"$PWD/dist/lib" -o convert
```

Realtime:

```c
dseehx_stream *s = dseehx_stream_new(44100, 88200, 2, 16, "pcm", 1, err, sizeof err);
int got = dseehx_stream_process(s, in, frames, out, out_cap);
int tail = dseehx_stream_flush(s, out, out_cap);
int latency = dseehx_stream_latency(s);   /* 144 frames for 44.1 -> 88.2 */
dseehx_stream_free(s);
```

The stream buffers arbitrary block sizes internally. Input must be 44.1/48 kHz
or a native >48 kHz rate; resample other rates first. The kernel is not
thread-safe (process-global overrides), so serialise calls or use one process
per worker.

Python example: `python3 examples/python_dseehx.py in.wav out`.

## Verified

- impulse response latency: 144 frames at 88.2 kHz, 256 at 176.4 kHz
- streaming vs one-shot: identical (max diff 0; 1 LSB only from 24-bit rounding)
- 44.1→88.2/176.4, 48→96, mono, FLAC/MP3/WAV round-trips
- 10 s of 44.1 kHz audio → 88.2 kHz in ~0.6 s (24 threads)

![before](docs/spectrum-before.png)
![after](docs/spectrum-after.png)

## Notes

- Output is delayed by the kernel's filter latency and is correspondingly
  shorter at the end (upstream write path behaviour). Compensate with
  `dseehx_stream_latency` if sample alignment matters.
- HEQ/F76/F80 are process-global overrides: not thread-safe.
- Effect is subtle on lossless 44.1 kHz (mode 2, F76 off); it is more visible
  on lossy sources (mode 3, F76 on).
- DSEE HX AI / DSEE Ultimate are not supported.
- DSEE HX and Music Center are Sony trademarks. Upstream is for research and
  interoperability; check local law and licences before redistribution.
