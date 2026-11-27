use dsee_kern::{process_pcm, MediaInfo};
fn main() {
    let rate: i32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(88200);
    let ch = 2usize;
    let frames = 44100;
    for amp in [1i32 << 30, 20000 * 65536] {
        let mut pcm = vec![0i32; frames * ch];
        pcm[100 * ch] = amp;
        pcm[100 * ch + 1] = amp;
        let info = MediaInfo { rate: 44100, channels: 2, bits: 16, bit_rate: 0,
            codec_name: "pcm".into(), path_has_cbr: false, duration: 0.0 };
        let (out, _) = process_pcm(&info, &pcm, rate, "32", true).unwrap();
        let mut top: Vec<(usize, f32)> = out.iter().enumerate().map(|(i, &v)| (i / ch, v.abs())).collect();
        top.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        println!("rate {rate} amp {amp}: top {:?}", &top[..6.min(top.len())]);
    }
}
