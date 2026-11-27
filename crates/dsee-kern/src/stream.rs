//! Streaming (realtime-capable) DSEE HX processor.
//!
//! The kernel is hop-based: for 44.1 kHz → 88.2 kHz it consumes 128 stereo
//! frames and produces 256. This wrapper buffers arbitrary block sizes and
//! converts interleaved f32 PCM to/from the kernel's Q31 representation.

use crate::error::{DseeError, Result};
use crate::media::MediaInfo;
use crate::process::{open_session, process_hops, Session};

/// Persistent DSEE HX stream. One instance per audio stream.
pub struct DseeStream {
    sess: Session,
    in_ch: usize,
    out_ch: usize,
    in_buf: Vec<i32>,
    latency_frames: usize,
    flushed: bool,
}

fn quantize(v: f32) -> i32 {
    if v.is_nan() {
        0
    } else if v >= 1.0 {
        2_147_483_520
    } else if v <= -1.0 {
        i32::MIN
    } else {
        (v as f64 * 2_147_483_648.0) as i32
    }
}

fn measure_latency(info: &MediaInfo, output_rate: i32, enable: bool) -> Result<usize> {
    let mut s = open_session(info, output_rate, "32", enable)?;
    let hops = 4;
    let (n_in, n_out, out_ch) = (s.n_in, s.n_out, info.channels as usize);
    let mut pcm = vec![0i32; n_in * hops];
    let amp = 1i32 << 30;
    pcm[0] = amp;
    pcm[1] = amp;
    let mut out = vec![0f32; n_out * hops];
    process_hops(&mut s, &pcm, hops, &mut out)?;
    let mut peak = 0f32;
    let mut peak_at = 0usize;
    for (i, v) in out.iter().enumerate() {
        let a = v.abs();
        if a > peak {
            peak = a;
            peak_at = i;
        }
    }
    if peak <= 0.0 {
        return Ok(0);
    }
    Ok(peak_at / out_ch)
}

impl DseeStream {
    /// `input_rate` must match the kernel work rate (44.1/48 kHz families or a
    /// native hi-res rate); callers must resample other rates first.
    pub fn new(
        input_rate: i32,
        output_rate: i32,
        channels: i32,
        source_bits: i32,
        codec_name: &str,
        enable: bool,
    ) -> Result<Self> {
        if !(1..=2).contains(&channels) {
            return Err(DseeError::Msg("channels must be 1 or 2".into()));
        }
        let bits = if matches!(source_bits, 8 | 16 | 24 | 32) {
            source_bits
        } else {
            16
        };
        let info = MediaInfo {
            rate: input_rate,
            channels,
            bits,
            bit_rate: 0,
            codec_name: codec_name.to_string(),
            path_has_cbr: false,
            duration: 0.0,
        };
        let sess = open_session(&info, output_rate, "32", enable)?;
        if sess.cfg.src != input_rate {
            return Err(DseeError::Msg(format!(
                "unsupported input rate {input_rate} Hz; resample to {} Hz first",
                sess.cfg.src
            )));
        }
        let latency_frames = measure_latency(&info, output_rate, enable).unwrap_or(0);
        Ok(Self {
            in_ch: channels as usize,
            out_ch: sess.cfg.rs_out as usize,
            in_buf: Vec::with_capacity(sess.n_in * 4),
            sess,
            latency_frames,
            flushed: false,
        })
    }

    /// Output frames of latency (the kernel's HEQ look-ahead). Hosts should
    /// report this to the graph so playback stays aligned.
    pub fn latency_frames(&self) -> usize {
        self.latency_frames
    }

    /// Nominal output/input rate ratio (e.g. 2 for 44.1 → 88.2).
    pub fn rate_ratio(&self) -> f64 {
        self.sess.cfg.dst as f64 / self.sess.cfg.src as f64
    }

    /// Feed interleaved f32 frames; produced samples are appended to `output`.
    /// All input is consumed (internal buffering).
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
        if input.len() % self.in_ch != 0 {
            return Err(DseeError::Msg(
                "input length is not a whole number of frames".into(),
            ));
        }
        if input.is_empty() {
            return Ok(());
        }
        self.flushed = false;
        self.in_buf.extend(input.iter().map(|&v| quantize(v)));
        self.run_hops(output, false)
    }

    fn run_hops(&mut self, output: &mut Vec<f32>, zeros: bool) -> Result<()> {
        let n_in = self.sess.n_in;
        let n_out = self.sess.n_out;
        let mut scratch = vec![0f32; n_out];
        loop {
            if zeros {
                if self.in_buf.len() < n_in {
                    self.in_buf.resize(n_in, 0);
                }
            } else if self.in_buf.len() < n_in {
                break;
            }
            let chunk: Vec<i32> = self.in_buf.drain(..n_in).collect();
            process_hops(&mut self.sess, &chunk, 1, &mut scratch)?;
            output.extend_from_slice(&scratch);
            if zeros {
                break;
            }
        }
        Ok(())
    }

    /// Flush the last partial hop and the filter tail. Call once at end of
    /// stream; further calls return nothing.
    pub fn flush(&mut self, output: &mut Vec<f32>) -> Result<()> {
        if self.flushed {
            return Ok(());
        }
        // Pad the pending block to one hop, then push a couple of zero hops so
        // the biquad/FIR history is flushed.
        self.in_buf.resize(self.sess.n_in, 0);
        for _ in 0..3 {
            self.run_hops(output, true)?;
        }
        self.flushed = true;
        Ok(())
    }
}
