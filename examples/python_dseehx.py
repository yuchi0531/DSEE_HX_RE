#!/usr/bin/env python3
"""DSEE HX streaming demo via ctypes.

Usage:
    python3 examples/python_dseehx.py in.wav out.wav [--rate 88200]

On Linux, put ffmpeg/ffprobe on PATH (or set DSEE_FFMPEG / DSEE_FFPROBE).
The offline API is the simplest integration path; the streaming API below is
what a player/plugin would use.
"""
import ctypes as C
import os
import subprocess
import sys
import wave

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
_candidates = [
    os.path.join(HERE, "dist", "lib", "libdseehx.so"),
    os.path.join(HERE, "src", "target", "release", "libdseehx.so"),
]
LIB = os.environ.get("DSEEHX_LIB") or next((p for p in _candidates if os.path.exists(p)), _candidates[0])


class Dsee:
    def __init__(self, path=LIB):
        self.lib = C.CDLL(path)
        L = self.lib
        L.dseehx_version.restype = C.c_char_p
        L.dseehx_convert.argtypes = [C.c_char_p, C.c_char_p, C.c_int, C.c_int, C.c_int, C.c_char_p, C.c_int]
        L.dseehx_convert.restype = C.c_int
        L.dseehx_stream_new.argtypes = [C.c_int, C.c_int, C.c_int, C.c_int, C.c_char_p, C.c_int, C.c_char_p, C.c_int]
        L.dseehx_stream_new.restype = C.c_void_p
        L.dseehx_stream_process.argtypes = [C.c_void_p, C.POINTER(C.c_float), C.c_int, C.POINTER(C.c_float), C.c_int]
        L.dseehx_stream_process.restype = C.c_int
        L.dseehx_stream_flush.argtypes = [C.c_void_p, C.POINTER(C.c_float), C.c_int]
        L.dseehx_stream_flush.restype = C.c_int
        L.dseehx_stream_latency.argtypes = [C.c_void_p]
        L.dseehx_stream_latency.restype = C.c_int
        L.dseehx_stream_ratio.argtypes = [C.c_void_p]
        L.dseehx_stream_ratio.restype = C.c_double
        L.dseehx_stream_free.argtypes = [C.c_void_p]

    def convert(self, src, dst, rate=0, bits=24, enable=True):
        err = C.create_string_buffer(512)
        rc = self.lib.dseehx_convert(src.encode(), dst.encode(), rate, bits, 1 if enable else 0, err, len(err))
        if rc != 0:
            raise RuntimeError(err.value.decode())
        return dst

    def stream(self, rate_out, channels, bits, codec="pcm"):
        err = C.create_string_buffer(512)
        h = self.lib.dseehx_stream_new(44100, rate_out, channels, bits, codec.encode(), 1, err, len(err))
        if not h:
            raise RuntimeError(err.value.decode())
        return h


def read_wav(path):
    with wave.open(path, "rb") as w:
        assert w.getsampwidth() == 2, "demo expects 16-bit PCM"
        ch, rate, n = w.getnchannels(), w.getframerate(), w.getnframes()
        import array
        a = array.array("h", w.readframes(n))
    return a, ch, rate


def write_wav(path, samples, channels, rate, bits=24):
    """samples: array of ints scaled to `bits`."""
    import struct
    with wave.open(path, "wb") as w:
        w.setnchannels(channels)
        w.setsampwidth(bits // 8)
        w.setframerate(rate)
        if bits == 16:
            w.writeframes(struct.pack("<%dh" % len(samples), *samples))
        elif bits == 24:
            buf = bytearray()
            for v in samples:
                buf += (v & 0xFFFFFF).to_bytes(3, "little")
            w.writeframes(bytes(buf))


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    src, dst = sys.argv[1], sys.argv[2]
    rate = 88200
    if "--rate" in sys.argv:
        rate = int(sys.argv[sys.argv.index("--rate") + 1])

    d = Dsee()
    print("libdseehx", d.lib.dseehx_version().decode())

    # --- offline API -----------------------------------------------------
    tmp = dst + ".offline.wav"
    d.convert(src, tmp, rate=rate, bits=24)
    print("offline ->", tmp)

    # --- streaming API ---------------------------------------------------
    pcm, ch, in_rate = read_wav(src)
    if in_rate not in (44100, 48000):
        raise SystemExit(f"streaming demo needs 44.1/48 kHz input, got {in_rate}")
    h = d.stream(rate, ch, 16, "pcm")
    lat = d.lib.dseehx_stream_latency(h)
    ratio = d.lib.dseehx_stream_ratio(h)
    print(f"stream: ratio={ratio}, latency={lat} frames")
    in_buf = (C.c_float * len(pcm))(*[v / 32768.0 for v in pcm])
    cap = int(len(pcm) * ratio) + 4096
    out_buf = (C.c_float * cap)()
    got = d.lib.dseehx_stream_process(h, in_buf, len(pcm) // ch, out_buf, cap)
    flat = [out_buf[i] for i in range(got * ch)]
    flush_buf = (C.c_float * 8192)()
    while True:
        n = d.lib.dseehx_stream_flush(h, flush_buf, 8192 // ch)
        if n <= 0:
            break
        flat += [flush_buf[i] for i in range(n * ch)]
    d.lib.dseehx_stream_free(h)
    total = len(flat) // ch
    samples = [max(-8388608, min(8388607, int(v * 8388608))) for v in flat]
    write_wav(dst + ".stream.wav", samples, ch, rate, 24)
    print("stream   ->", dst + ".stream.wav", f"{total} frames")


if __name__ == "__main__":
    sys.exit(main())
