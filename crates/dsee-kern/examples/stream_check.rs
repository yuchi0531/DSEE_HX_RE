//! Compare block-streaming against one-shot process_pcm.
//! cargo run -p dsee-kern --release --example stream_check -- <in.wav> <rate>
use dsee_kern::{process_pcm, DseeStream, MediaInfo};
use std::env;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let rate: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(88200);
    let channels: i32 = 2;
    let ch = channels as usize;
    let frames = 44100 * 2;
    // 1 kHz stereo sine, 16-bit-ish Q31
    let mut pcm = Vec::with_capacity(frames * ch);
    for i in 0..frames {
        let v = ((i as f64 * 2.0 * std::f64::consts::PI * 1000.0 / 44100.0).sin()
            * 0.5
            * 2147483647.0) as i32;
        pcm.push(v);
        pcm.push(v);
    }
    // trim to whole hops
    let info = MediaInfo {
        rate: 44100,
        channels,
        bits: 16,
        bit_rate: 0,
        codec_name: "pcm".into(),
        path_has_cbr: false,
        duration: 0.0,
    };
    let (whole, _) = process_pcm(&info, &pcm, rate, "32", true).expect("process_pcm");
    let want_frames = whole.len() / ch;

    let mut st = DseeStream::new(44100, rate, channels, 16, "pcm", true).expect("stream");
    println!("latency={} frames, ratio={}", st.latency_frames(), st.rate_ratio());
    let mut out = Vec::new();
    let mut pos = 0;
    let blocks = [37usize, 1, 500, 256, 999];
    let mut bi = 0;
    while pos < frames {
        let n = blocks[bi % blocks.len()].min(frames - pos);
        bi += 1;
        let chunk: Vec<f32> = pcm[pos * ch..(pos + n) * ch]
            .iter()
            .map(|&v| v as f32 / 2147483648.0)
            .collect();
        st.process(&chunk, &mut out).expect("process");
        pos += n;
    }
    let got_frames = out.len() / ch;
    println!("one-shot {want_frames} frames, stream {got_frames} frames");
    let n = got_frames.min(want_frames);
    let mut maxd = 0f32;
    for i in 0..n * ch {
        let d = (out[i] - whole[i]).abs();
        if d > maxd {
            maxd = d;
        }
    }
    println!("max |stream - one-shot| = {maxd:e}");
}
