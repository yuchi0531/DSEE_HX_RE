//! dseehx — offline DSEE HX converter.
//!
//! Wraps the vendored, disassembly-derived DSEE HX kernel (HEQ + DSX/F76/F80)
//! from Sony Music Center and runs it over any file ffmpeg can decode.

use dsee_kern::{
    default_output_path, process_file_with_progress, set_ffmpeg_override, set_ffprobe_override,
    ProcessRequest,
};
use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const RATES: [i32; 16] = [
    8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000, 128000,
    144000, 176400, 192000,
];

const USAGE: &str = "\
dseehx — offline Sony DSEE HX (Music Center filter) converter

USAGE:
    dseehx [OPTIONS] <INPUT>...

ARGS:
    <INPUT>...            Audio files, or directories (scanned one level)

OPTIONS:
    -o, --out-dir <DIR>   Output directory (default: alongside the input)
    -r, --rate <HZ>       Output sample rate (default: 2x source up to 48 kHz,
                          otherwise the source rate)
    -b, --bits <N>        Output bit depth: 16, 24 or 32 (default: 24)
    -l, --level <N>       Force F76 level 1..=16 (default: auto from content)
        --no-heq          Bypass the HEQ pre-filter (not stock behaviour)
        --ffmpeg <PATH>   ffmpeg binary (default: $DSEE_FFMPEG, PATH, exe dir)
        --ffprobe <PATH>  ffprobe binary (default: sibling of ffmpeg)
        --wav             Force WAV output even for FLAC/ALAC sources
    -h, --help            Print this help
    -V, --version         Print version
";

#[derive(Debug)]
struct Opts {
    inputs: Vec<PathBuf>,
    out_dir: Option<PathBuf>,
    rate: Option<i32>,
    bits: String,
    level: Option<i32>,
    heq: bool,
    ffmpeg: Option<PathBuf>,
    ffprobe: Option<PathBuf>,
    force_wav: bool,
}

fn parse_args() -> Result<Opts, String> {
    let mut o = Opts {
        inputs: Vec::new(),
        out_dir: None,
        rate: None,
        bits: "24".into(),
        level: None,
        heq: true,
        ffmpeg: None,
        ffprobe: None,
        force_wav: false,
    };
    let mut it = env::args_os().skip(1);
    while let Some(a) = it.next() {
        let s = a.to_string_lossy().to_string();
        let mut need = |name: &str| -> Result<OsString, String> {
            it.next().ok_or_else(|| format!("{name} needs a value"))
        };
        match s.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("dseehx {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-o" | "--out-dir" => {
                o.out_dir = Some(PathBuf::from(need("--out-dir")?));
            }
            "-r" | "--rate" => {
                let v = need("--rate")?;
                let r: i32 = v.to_string_lossy().parse().map_err(|_| "bad --rate")?;
                if !RATES.contains(&r) {
                    return Err(format!("unsupported rate {r}; one of {RATES:?}"));
                }
                o.rate = Some(r);
            }
            "-b" | "--bits" => {
                let v = need("--bits")?.to_string_lossy().to_string();
                if !matches!(v.as_str(), "16" | "24" | "32") {
                    return Err("--bits must be 16, 24 or 32".into());
                }
                o.bits = v;
            }
            "-l" | "--level" => {
                let v = need("--level")?;
                let n: i32 = v.to_string_lossy().parse().map_err(|_| "bad --level")?;
                if !(1..=16).contains(&n) {
                    return Err("--level must be 1..=16".into());
                }
                o.level = Some(n);
            }
            "--no-heq" => o.heq = false,
            "--wav" => o.force_wav = true,
            "--ffmpeg" => o.ffmpeg = Some(PathBuf::from(need("--ffmpeg")?)),
            "--ffprobe" => o.ffprobe = Some(PathBuf::from(need("--ffprobe")?)),
            _ if s.starts_with('-') => return Err(format!("unknown option {s}")),
            _ => o.inputs.push(PathBuf::from(a)),
        }
    }
    if o.inputs.is_empty() {
        return Err("no input files".into());
    }
    Ok(o)
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn exe_dir() -> Option<PathBuf> {
    env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

fn resolve_tool(explicit: Option<PathBuf>, env_key: &str, name: &str) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p);
    }
    if let Ok(p) = env::var(env_key) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    find_in_path(name).or_else(|| exe_dir().map(|d| d.join(name)).filter(|p| p.is_file()))
}

/// Music Center's InputFsconv maps every <=48 kHz source into the 44.1 or
/// 48 kHz family first; the visible output must be one of that family's rates.
fn resolve_rate(src: i32, requested: Option<i32>) -> Result<i32, String> {
    if src <= 48_000 {
        let base = if src % 4000 != 0 { 44_100 } else { 48_000 };
        let allowed = [base, base * 2, base * 4];
        match requested {
            None => Ok(base * 2),
            Some(r) if allowed.contains(&r) => Ok(r),
            Some(r) => Err(format!(
                "{src} Hz source supports {allowed:?}; {r} Hz needs a different resampler"
            )),
        }
    } else {
        let allowed = [src, (src * 2).min(192_000)];
        match requested {
            None => Ok(src),
            Some(r) if allowed.contains(&r) => Ok(r),
            Some(r) => Err(format!("{src} Hz source supports {allowed:?}, not {r} Hz")),
        }
    }
}

fn expand_inputs(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            let rd = std::fs::read_dir(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let mut entries: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|q| q.is_file())
                .collect();
            entries.sort();
            out.extend(entries);
        } else if p.is_file() {
            out.push(p.clone());
        } else {
            return Err(format!("{}: not found", p.display()));
        }
    }
    Ok(out)
}

fn main() -> ExitCode {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("dseehx: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let ffmpeg = resolve_tool(opts.ffmpeg.clone(), "DSEE_FFMPEG", "ffmpeg");
    let ffprobe = resolve_tool(
        opts.ffprobe.clone(),
        "DSEE_FFPROBE",
        "ffprobe",
    )
    .or_else(|| {
        ffmpeg
            .as_ref()
            .and_then(|ff| ff.parent().map(|d| d.join("ffprobe")))
            .filter(|p| p.is_file())
    });
    let (Some(ffmpeg), Some(ffprobe)) = (ffmpeg, ffprobe) else {
        eprintln!("dseehx: ffmpeg/ffprobe not found (use --ffmpeg/--ffprobe or PATH)");
        return ExitCode::from(2);
    };
    set_ffmpeg_override(Some(ffmpeg));
    set_ffprobe_override(Some(ffprobe));
    if let Some(l) = opts.level {
        dsee_kern::set_level_override(l);
    }
    dsee_kern::set_heq_enabled(opts.heq);

    let inputs = match expand_inputs(&opts.inputs) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("dseehx: {e}");
            return ExitCode::from(2);
        }
    };
    if inputs.is_empty() {
        eprintln!("dseehx: no audio files found");
        return ExitCode::from(2);
    }

    let out_dir = opts.out_dir.clone().unwrap_or_else(|| PathBuf::from("."));
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        eprintln!("dseehx: {}: {e}", out_dir.display());
        return ExitCode::from(2);
    }

    let mut failures = 0usize;
    for (i, input) in inputs.iter().enumerate() {
        let info = match dsee_kern::probe(input) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[{}/{}] {}: {e}", i + 1, inputs.len(), input.display());
                failures += 1;
                continue;
            }
        };
        let rate = match resolve_rate(info.rate, opts.rate) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[{}/{}] {}: {e}", i + 1, inputs.len(), input.display());
                failures += 1;
                continue;
            }
        };
        let mut out_path = default_output_path(input, &out_dir, rate);
        if opts.force_wav {
            out_path.set_extension("wav");
        }
        eprintln!(
            "[{}/{}] {} -> {} ({} Hz {} bit -> {} Hz {} bit)",
            i + 1,
            inputs.len(),
            input.display(),
            out_path.display(),
            info.rate,
            info.bits,
            rate,
            opts.bits
        );

        let req = ProcessRequest {
            input,
            output: &out_path,
            output_rate: rate,
            output_bits: &opts.bits,
            enable: true,
        };
        let t0 = Instant::now();
        let report = process_file_with_progress(&req, Some(|done: usize, total: usize| {
            if total > 0 {
                let pct = (done * 100 / total).min(100);
                eprint!("\r    {pct:3}% ({done}/{total} hops)");
            }
        }));
        match report {
            Ok(r) => {
                eprintln!(
                    "\r    ok: {} Hz, mode={}, f76={}, f80={}, {:.2}s",
                    r.wav_rate,
                    r.mode,
                    r.f76,
                    r.f80,
                    t0.elapsed().as_secs_f64()
                );
            }
            Err(e) => {
                eprintln!("\r    failed: {e}");
                failures += 1;
            }
        }
    }

    if failures > 0 {
        eprintln!("{failures} of {} file(s) failed", inputs.len());
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
