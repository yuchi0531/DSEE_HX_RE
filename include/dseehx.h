/* dseehx.h — C ABI for Sony DSEE HX (Music Center filter port).
 *
 * Link:  -L<dir> -ldseehx   (libdseehx.so)
 * The kernel has process-global override flags; serialise calls or use one
 * process per worker thread.
 */
#ifndef DSEEHX_H
#define DSEEHX_H

#ifdef __cplusplus
extern "C" {
#endif

/* Version string, e.g. "0.1.0". */
const char *dseehx_version(void);

/* --- Offline file conversion (requires ffmpeg + ffprobe on PATH) --------- */

/* Convert `input` to `output`.
 *   out_rate: target Hz, 0 = auto (2x for <=48 kHz, source rate above)
 *   bits:     16, 24 or 32
 *   enable:   0 = bypass kernel (copy), 1 = DSEE HX
 * Returns 0 on success, -1 on error (message written to err, NUL-terminated). */
int dseehx_convert(const char *input, const char *output, int out_rate, int bits,
                   int enable, char *err, int err_cap);

/* --- Streaming / realtime ------------------------------------------------ */

typedef struct dseehx_stream dseehx_stream;

/* Create a stream. input_rate must be 44100/48000 or a native >48 kHz rate;
 * other rates must be resampled by the caller. codec is an ffmpeg codec name
 * ("pcm", "flac", "mp3", ...); NULL means "pcm". Returns NULL on error. */
dseehx_stream *dseehx_stream_new(int input_rate, int output_rate, int channels,
                                 int bits, const char *codec, int enable,
                                 char *err, int err_cap);

/* Feed interleaved f32 frames. Writes at most out_frames frames, returns the
 * frames written, or -1 on error. Unwritten output stays queued, so a small
 * buffer is safe (drain it with repeated calls/flush).
 * Size out for at least ceil(in_frames * rate_ratio) + 1024 frames. */
int dseehx_stream_process(dseehx_stream *s, const float *in, int in_frames,
                          float *out, int out_frames);

/* Flush the final partial hop and filter tail. Returns frames written. */
int dseehx_stream_flush(dseehx_stream *s, float *out, int out_frames);

/* Kernel latency in output frames (HEQ look-ahead). */
int dseehx_stream_latency(dseehx_stream *s);

/* Output/input rate ratio (2.0 for 44.1 -> 88.2 kHz). */
double dseehx_stream_ratio(dseehx_stream *s);

void dseehx_stream_free(dseehx_stream *s);

/* --- Global overrides (set before creating streams / converting) --------- */

/* Force F76 level 1..=16; 0 = automatic content-based selection. */
void dseehx_set_level(int level);

/* 1 = HEQ on (default), 0 = bypass. */
void dseehx_set_heq(int enabled);

#ifdef __cplusplus
}
#endif

#endif /* DSEEHX_H */
