//! C ABI for DSEE HX.
//!
//! Two entry points:
//!   * `dseehx_convert`      — whole file in, whole file out (needs ffmpeg).
//!   * `dseehx_stream_*`     — realtime float interleaved PCM, one stream.
//!
//! The kernel is not thread-safe (it uses process-global override flags), so
//! serialise calls per process or load one library instance per worker.

use dsee_kern::{
    probe, process_file_with_progress, set_ffmpeg_override, set_heq_enabled, set_level_override,
    set_ffprobe_override, DseeStream, ProcessRequest,
};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::PathBuf;
use std::ptr;

fn cstr(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(p) }.to_str().ok().map(str::to_owned)
}

fn write_err(err: *mut c_char, cap: c_int, msg: &str) {
    if err.is_null() || cap <= 0 {
        return;
    }
    let mut bytes = msg.as_bytes().to_vec();
    let cap = cap as usize;
    if bytes.len() + 1 > cap {
        bytes.truncate(cap.saturating_sub(1));
    }
    bytes.push(0);
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr() as *const c_char, err, bytes.len());
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn sibling(ff: &PathBuf, name: &str) -> Option<PathBuf> {
    ff.parent().map(|d| d.join(name)).filter(|p| p.is_file())
}

/// Resolve ffmpeg/ffprobe once: env vars, then PATH, then the ffmpeg sibling.
fn ensure_media_tools() -> Result<(), String> {
    let ffmpeg = std::env::var_os("DSEE_FFMPEG")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| find_in_path("ffmpeg"))
        .ok_or_else(|| "ffmpeg not found (set DSEE_FFMPEG or PATH)".to_string())?;
    let ffprobe = std::env::var_os("DSEE_FFPROBE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| find_in_path("ffprobe"))
        .or_else(|| sibling(&ffmpeg, "ffprobe"))
        .ok_or_else(|| "ffprobe not found (set DSEE_FFPROBE or PATH)".to_string())?;
    set_ffmpeg_override(Some(ffmpeg));
    set_ffprobe_override(Some(ffprobe));
    Ok(())
}

/// Convert one file. Returns 0 on success, negative on error.
///
/// # Safety
/// `input`/`output` must be NUL-terminated UTF-8; `err` may be null.
#[no_mangle]
pub unsafe extern "C" fn dseehx_convert(
    input: *const c_char,
    output: *const c_char,
    out_rate: c_int,
    bits: c_int,
    enable: c_int,
    err: *mut c_char,
    err_cap: c_int,
) -> c_int {
    let Some(input) = cstr(input) else {
        write_err(err, err_cap, "input is null or invalid UTF-8");
        return -1;
    };
    let Some(output) = cstr(output) else {
        write_err(err, err_cap, "output is null or invalid UTF-8");
        return -1;
    };
    if !matches!(bits, 16 | 24 | 32) {
        write_err(err, err_cap, "bits must be 16, 24 or 32");
        return -1;
    }
    if let Err(e) = ensure_media_tools() {
        write_err(err, err_cap, &e);
        return -1;
    }
    let in_path = PathBuf::from(input);
    let out_path = PathBuf::from(output);
    // Rate 0 = 2x for <=48 kHz, otherwise keep the source rate.
    let rate = if out_rate > 0 {
        out_rate
    } else {
        match probe(&in_path) {
            Ok(i) if i.rate <= 48_000 => (i.rate * 2).min(192_000),
            Ok(i) => i.rate,
            Err(e) => {
                write_err(err, err_cap, &e.to_string());
                return -1;
            }
        }
    };
    let bits = bits.to_string();
    let req = ProcessRequest {
        input: &in_path,
        output: &out_path,
        output_rate: rate,
        output_bits: &bits,
        enable: enable != 0,
    };
    match process_file_with_progress(&req, None::<fn(usize, usize)>) {
        Ok(_) => 0,
        Err(e) => {
            write_err(err, err_cap, &e.to_string());
            -1
        }
    }
}

/// Force F76 level 1..=16; 0 = automatic. Must be set before creating streams.
#[no_mangle]
pub extern "C" fn dseehx_set_level(level: c_int) {
    set_level_override(level);
}

/// Enable (1) or bypass (0) HEQ.
#[no_mangle]
pub extern "C" fn dseehx_set_heq(enabled: c_int) {
    set_heq_enabled(enabled != 0);
}

struct StreamBox {
    inner: DseeStream,
    pending: Vec<f32>,
    channels: usize,
    done: bool,
}

/// Create a streaming processor. Returns NULL on error.
///
/// `input_rate` must be 44100/48000 (or a native >48 kHz rate); other rates
/// must be resampled by the caller. `codec_name` is an ffmpeg codec name
/// (`pcm`, `flac`, `mp3`, ...) used for Music Center's mode selection.
///
/// # Safety
/// `codec` must be NUL-terminated when non-null.
#[no_mangle]
pub unsafe extern "C" fn dseehx_stream_new(
    input_rate: c_int,
    output_rate: c_int,
    channels: c_int,
    bits: c_int,
    codec: *const c_char,
    enable: c_int,
    err: *mut c_char,
    err_cap: c_int,
) -> *mut c_void {
    let codec = cstr(codec).unwrap_or_else(|| "pcm".to_string());
    match DseeStream::new(input_rate, output_rate, channels, bits, &codec, enable != 0) {
        Ok(inner) => {
            let boxed = Box::new(StreamBox {
                inner,
                pending: Vec::new(),
                channels: channels.max(1) as usize,
                done: false,
            });
            Box::into_raw(boxed) as *mut c_void
        }
        Err(e) => {
            write_err(err, err_cap, &e.to_string());
            ptr::null_mut()
        }
    }
}

unsafe fn stream_mut<'a>(s: *mut c_void) -> Option<&'a mut StreamBox> {
    (s as *mut StreamBox).as_mut()
}

fn drain(s: &mut StreamBox, out: *mut f32, out_frames: c_int) -> c_int {
    if out.is_null() || out_frames < 0 {
        return -1;
    }
    let want = out_frames as usize * s.channels;
    let n = want.min(s.pending.len());
    if n > 0 {
        unsafe {
            ptr::copy_nonoverlapping(s.pending.as_ptr(), out, n);
        }
        s.pending.drain(..n);
    }
    (n / s.channels) as c_int
}

/// Feed `in_frames` interleaved f32 frames; writes up to `out_frames` frames to
/// `out`, returns frames written (>=0) or -1. Leftovers stay queued.
///
/// # Safety
/// Pointers must be valid for the given lengths.
#[no_mangle]
pub unsafe extern "C" fn dseehx_stream_process(
    s: *mut c_void,
    input: *const f32,
    in_frames: c_int,
    out: *mut f32,
    out_frames: c_int,
) -> c_int {
    let Some(s) = stream_mut(s) else { return -1 };
    if input.is_null() || in_frames < 0 {
        return -1;
    }
    let samples = in_frames as usize * s.channels;
    let slice = std::slice::from_raw_parts(input, samples);
    if s.inner.process(slice, &mut s.pending).is_err() {
        return -1;
    }
    s.done = false;
    drain(s, out, out_frames)
}

/// Flush the final hop and filter tail; returns frames written (>=0) or -1.
///
/// # Safety
/// `out` must be valid for `out_frames * channels` floats.
#[no_mangle]
pub unsafe extern "C" fn dseehx_stream_flush(
    s: *mut c_void,
    out: *mut f32,
    out_frames: c_int,
) -> c_int {
    let Some(s) = stream_mut(s) else { return -1 };
    if s.done {
        return drain(s, out, out_frames);
    }
    if s.inner.flush(&mut s.pending).is_err() {
        return -1;
    }
    s.done = true;
    drain(s, out, out_frames)
}

/// Kernel latency in output frames (HEQ look-ahead).
#[no_mangle]
pub extern "C" fn dseehx_stream_latency(s: *mut c_void) -> c_int {
    unsafe { stream_mut(s) }
        .map(|s| s.inner.latency_frames() as c_int)
        .unwrap_or(0)
}

/// Output/input rate ratio, e.g. 2.0 for 44.1 → 88.2 kHz.
#[no_mangle]
pub extern "C" fn dseehx_stream_ratio(s: *mut c_void) -> f64 {
    unsafe { stream_mut(s) }
        .map(|s| s.inner.rate_ratio())
        .unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn dseehx_stream_free(s: *mut c_void) {
    if !s.is_null() {
        unsafe {
            drop(Box::from_raw(s as *mut StreamBox));
        }
    }
}

/// Library version as a static NUL-terminated string.
#[no_mangle]
pub extern "C" fn dseehx_version() -> *const c_char {
    static VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "\0");
    VERSION.as_ptr() as *const c_char
}
