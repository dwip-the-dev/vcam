//! vcam_cli — desktop test runner for the exact Rust+C pipeline used on Android.
//!
//! Subcommands:
//!   version
//!   validate  --preset <xml> [--out <canonical.xml>]
//!   grade     --input <jpg|png> --preset <xml> --output <out> [--format jpeg|png16] [--quality 97] [--max-dim N] [--lut-dir DIR]
//!   burst     --raw <f0.raw,f1.raw,...> --width W --height H --preset <xml> --output <out> [options]
//!   dng       --input <file.dng> --preset <xml> --output <out> [--format jpeg|png16|dng] [--quality 97] [--lut-dir DIR]
//!   benchmark --input <jpg|png> --preset <xml> [--iterations N] [--max-dim N] [--lut-dir DIR]

use std::collections::HashMap;
use std::process::ExitCode;
use vcam_engine::align::cfa_from_str;
use vcam_engine::imageio::{decode_image_rgb8, encode_jpeg_planes, encode_png16_planes};
use vcam_engine::linear::{decode_dng, DngImage};
use vcam_engine::merge::{BurstConfig, BurstSession, FrameMeta, OutputOptions};
use vcam_engine::preview::PreviewSession;
use vcam_engine::timing::now_ms;
use vcam_engine::xml_preset::{parse_preset, Preset};

struct Args {
    cmd: String,
    flags: HashMap<String, Vec<String>>,
    multi: HashMap<String, Vec<String>>,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut it = std::env::args().skip(1);
        let cmd = match it.next() {
            Some(c) => c,
            None => return Ok(Self { cmd: "help".into(), flags: HashMap::new(), multi: HashMap::new() }),
        };
        let mut flags: HashMap<String, Vec<String>> = HashMap::new();
        let mut multi: HashMap<String, Vec<String>> = HashMap::new();
        while let Some(a) = it.next() {
            if !a.starts_with("--") {
                return Err(format!("unexpected argument '{a}'"));
            }
            let key = a.trim_start_matches("--").to_string();
            if ["bracket", "help", "json"].contains(&key.as_str()) {
                flags.insert(key, vec!["true".into()]);
                continue;
            }
            let val = it.next().ok_or_else(|| format!("missing value for --{key}"))?;
            multi.entry(key.clone()).or_default().push(val.clone());
            flags.entry(key).or_default().push(val);
        }
        Ok(Self { cmd, flags, multi })
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.flags.get(k).and_then(|v| v.last()).map(|s| s.as_str())
    }
    fn req(&self, k: &str) -> Result<&str, String> {
        self.get(k).ok_or_else(|| format!("missing required option --{k}"))
    }
    fn flag(&self, k: &str) -> bool {
        self.flags.contains_key(k)
    }
    fn f32(&self, k: &str, default: f32) -> f32 {
        self.get(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(default)
    }
    fn usize(&self, k: &str, default: usize) -> usize {
        self.get(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(default)
    }
}

fn usage() -> &'static str {
    "vcam_cli — vcam engine desktop test runner\n\n\
Usage:\n  \
  vcam_cli version\n  \
  vcam_cli validate  --preset <xml> [--out <canonical.xml>]\n  \
  vcam_cli grade     --input <jpg|png> --preset <xml> --output <out> [--format jpeg|png16] [--quality 97] [--max-dim 0] [--lut-dir DIR]\n  \
  vcam_cli burst     --raw <f0.raw,f1.raw,...> --width W --height H --preset <xml> --output <out> [--format jpeg|png16|dng] [--quality 97] [--zoom 1] [--bracket]\n                     [--cfa rggb] [--black 64] [--white 1023] [--ccm r00,r01,r02,r10,r11,r12,r20,r21,r22] [--lut-dir DIR]\n                     [--frame-meta iso,exposure_ns,wbR,wbG,wbB] (repeatable, one per frame; default 100,10000000,1,1,1)\n                     [--wb r,g,b] [--iso N] [--exposure-ns N]\n  \
  vcam_cli dng       --input <file.dng> --preset <xml> --output <out> [--format jpeg|png16|dng] [--quality 97] [--lut-dir DIR] [--iso N] [--exposure-ns N]\n  \
  vcam_cli benchmark --input <jpg|png> --preset <xml> [--iterations 3] [--max-dim 1600] [--lut-dir DIR]\n"
}

fn parse_ccm_arg(s: &str) -> Result<[f32; 9], String> {
    let v: Vec<f32> = s.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect();
    if v.len() != 9 {
        return Err("--ccm needs 9 comma separated floats".into());
    }
    let mut m = [0.0f32; 9];
    m.copy_from_slice(&v);
    Ok(m)
}

fn load_preset(path: &str) -> Result<Preset, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read preset {path}: {e}"))?;
    let (p, warnings) = parse_preset(&text)?;
    for w in warnings {
        eprintln!("warning: {w}");
    }
    Ok(p)
}

fn cmd_validate(a: &Args) -> Result<(), String> {
    let path = a.req("preset")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let (p, warnings) = parse_preset(&text)?;
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    let canonical = p.to_xml();
    match a.get("out") {
        Some(o) => {
            std::fs::write(o, &canonical).map_err(|e| format!("cannot write {o}: {e}"))?;
            println!("valid preset '{}' ({}) -> {o} ({} warnings)", p.name, p.id, warnings.len());
        }
        None => {
            println!("valid preset '{}' ({})", p.name, p.id);
            print!("{canonical}");
        }
    }
    Ok(())
}

fn cmd_grade(a: &Args) -> Result<(), String> {
    let input = a.req("input")?;
    let preset_path = a.req("preset")?;
    let output = a.req("output")?;
    let lut_dir = a.get("lut-dir");
    let quality = a.usize("quality", 97).clamp(60, 100) as u32;
    let max_dim = a.usize("max-dim", 8192).clamp(64, 16384);
    let format = a.get("format").unwrap_or("jpeg").to_ascii_lowercase();
    let preset = load_preset(preset_path)?;
    let t0 = now_ms();
    let bytes = std::fs::read(input).map_err(|e| format!("cannot read {input}: {e}"))?;
    let session = PreviewSession::create(&bytes, max_dim)?;
    let t_create = now_ms() - t0;
    let t1 = now_ms();
    let out_bytes = match format.as_str() {
        "png16" | "png" => encode_png16_planes(&session.grade_planar(&preset, lut_dir))?,
        _ => session.grade(&preset.to_xml(), lut_dir, quality)?,
    };
    let t_grade = now_ms() - t1;
    std::fs::write(output, &out_bytes).map_err(|e| format!("cannot write {output}: {e}"))?;
    println!("graded {} -> {} [{} {} bytes] preset='{}'", input, output, format, out_bytes.len(), preset.name);
    println!("VCAM_TIMING stage=grade decode_ms={:.1} color_ms={:.1} encode_ms={:.1} total_ms={:.1}", t_create, t_grade, 0.0, now_ms() - t0);
    Ok(())
}

fn cmd_benchmark(a: &Args) -> Result<(), String> {
    let input = a.req("input")?;
    let preset_path = a.req("preset")?;
    let lut_dir = a.get("lut-dir");
    let iterations = a.usize("iterations", 3).clamp(1, 50);
    let max_dim = a.usize("max-dim", 1600).clamp(64, 16384);
    let preset = load_preset(preset_path)?;
    let bytes = std::fs::read(input).map_err(|e| format!("cannot read {input}: {e}"))?;
    let t0 = now_ms();
    let session = PreviewSession::create(&bytes, max_dim)?;
    let decode_ms = now_ms() - t0;
    println!("benchmark: {} ({}), preset='{}', max_dim={}, iterations={}", input, session.info(), preset.name, max_dim, iterations);
    let mut grade_total = 0.0;
    let mut encode_total = 0.0;
    let mut size = 0usize;
    for i in 0..iterations {
        let t1 = now_ms();
        let img = session.grade_planar(&preset, lut_dir);
        let t2 = now_ms();
        let jpg = encode_jpeg_planes(&img, preset.output.jpeg_quality as u8, true)?;
        let t3 = now_ms();
        grade_total += t2 - t1;
        encode_total += t3 - t2;
        size = jpg.len();
        println!("  iter {}: grade_ms={:.1} encode_ms={:.1} jpeg_bytes={}", i + 1, t2 - t1, t3 - t2, jpg.len());
    }
    println!(
        "summary: decode_ms={:.1} avg_grade_ms={:.1} avg_encode_ms={:.1} jpeg_bytes={}",
        decode_ms,
        grade_total / iterations as f64,
        encode_total / iterations as f64,
        size
    );
    if a.flag("json") {
        let report = serde_json::json!({
            "input": input, "preset": preset.id, "max_dim": max_dim, "iterations": iterations,
            "decode_ms": decode_ms, "avg_grade_ms": grade_total / iterations as f64,
            "avg_encode_ms": encode_total / iterations as f64, "jpeg_bytes": size
        });
        println!("{report}");
    }
    Ok(())
}

fn parse_frame_metas(a: &Args) -> Vec<FrameMeta> {
    let default = FrameMeta {
        iso: a.f32("iso", 100.0),
        exposure_ns: a.f32("exposure-ns", 10_000_000.0),
        wb: {
            let wb = a.get("wb").unwrap_or("1,1,1");
            let v: Vec<f32> = wb.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect();
            if v.len() == 3 { [v[0], v[1], v[2]] } else { [1.0, 1.0, 1.0] }
        },
    };
    let mut metas = Vec::new();
    if let Some(list) = a.multi.get("frame-meta") {
        for item in list {
            let v: Vec<f32> = item.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect();
            if v.len() >= 5 {
                metas.push(FrameMeta { iso: v[0], exposure_ns: v[1], wb: [v[2], v[3], v[4]] });
            } else {
                metas.push(default);
            }
        }
    }
    metas
}

fn cmd_burst(a: &Args) -> Result<(), String> {
    let raw_list = a.req("raw")?;
    let width = a.usize("width", 0);
    let height = a.usize("height", 0);
    if width == 0 || height == 0 {
        return Err("--width and --height are required".into());
    }
    let preset_path = a.req("preset")?;
    let output = a.req("output")?;
    let lut_dir = a.get("lut-dir").map(|s| s.to_string());
    let format = a.get("format").unwrap_or("jpeg").to_ascii_lowercase();
    let quality = a.usize("quality", 97).clamp(60, 100) as u32;
    let zoom = a.f32("zoom", 1.0);
    let cfa = cfa_from_str(a.get("cfa").unwrap_or("rggb"))?;
    let black = a.f32("black", 64.0);
    let white = a.f32("white", 1023.0);
    let ccm = match a.get("ccm") {
        Some(s) => parse_ccm_arg(s)?,
        None => [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
    };
    let preset = load_preset(preset_path)?;
    let raw_files: Vec<&str> = raw_list.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    let metas = parse_frame_metas(a);
    let cfg = BurstConfig {
        width, height, cfa, black, white, ccm, preset,
        lut_dir,
        bracket: a.flag("bracket"),
        zoom,
    };
    let mut session = BurstSession::new(cfg)?;
    let t0 = now_ms();
    let mut used_metas = Vec::new();
    for (i, path) in raw_files.iter().enumerate() {
        // Memory-map RAW frames so 25 MB+ files never need a second user-space copy.
        let file = std::fs::File::open(path).map_err(|e| format!("cannot open raw frame {path}: {e}"))?;
        let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| format!("cannot mmap raw frame {path}: {e}"))?;
        let meta = metas.get(i).copied().unwrap_or(FrameMeta { iso: a.f32("iso", 100.0), exposure_ns: a.f32("exposure-ns", 10_000_000.0), wb: [1.0, 1.0, 1.0] });
        used_metas.push(meta);
        let rep = session.add_frame(&map, meta)?;
        println!(
            "frame {:>2}: {:?} shift=({:+.2},{:+.2}) confidence={:.2} sharpness={:.3} align_ms={:.1} merge_ms={:.1}",
            i, rep.status, rep.shift_px[0], rep.shift_px[1], rep.confidence, rep.sharpness, rep.align_ms, rep.merge_ms
        );
    }
    let t_add = now_ms() - t0;
    let t1 = now_ms();
    let fin = session.finish(OutputOptions { format, jpeg_quality: quality, chroma_444: true, rotate_cw: 0 })?;
    let t_finish = now_ms() - t1;
    std::fs::write(output, &fin.bytes).map_err(|e| format!("cannot write {output}: {e}"))?;
    println!("merged {} frames -> {} ({}x{}, {} bytes, sharpest frame #{}, bracket={})", used_metas.len(), output, fin.width, fin.height, fin.bytes.len(), fin.sharpest_frame, fin.bracket_mode);
    println!("VCAM_TIMING stage=cli_burst capture_ms=0.0 align_ms={:.1} merge_ms={:.1} denoise_ms={:.1} color_ms={:.1} encode_ms={:.1} engine_ms={:.1} total_wall_ms={:.1}",
        fin.timings.align_ms, fin.timings.merge_ms, fin.timings.denoise_ms, fin.timings.color_ms, fin.timings.encode_ms, fin.timings.engine_total_ms(), t_add + t_finish);
    Ok(())
}

fn cmd_dng(a: &Args) -> Result<(), String> {
    let input = a.req("input")?;
    let preset_path = a.req("preset")?;
    let output = a.req("output")?;
    let lut_dir = a.get("lut-dir").map(|s| s.to_string());
    let format = a.get("format").unwrap_or("jpeg").to_ascii_lowercase();
    let quality = a.usize("quality", 97).clamp(60, 100) as u32;
    let preset = load_preset(preset_path)?;
    let bytes = std::fs::read(input).map_err(|e| format!("cannot read {input}: {e}"))?;
    let dng = decode_dng(&bytes)?;
    let t0 = now_ms();
    let out_bytes = match dng {
        DngImage::Cfa(cfa) => {
            let raw_le: Vec<u8> = cfa.raw16.iter().flat_map(|v| v.to_le_bytes()).collect();
            let cfg = BurstConfig {
                width: cfa.width, height: cfa.height, cfa: cfa.cfa, black: cfa.black, white: cfa.white,
                ccm: cfa.ccm, preset, lut_dir, bracket: false, zoom: a.f32("zoom", 1.0),
            };
            let mut s = BurstSession::new(cfg)?;
            let meta = FrameMeta { iso: a.f32("iso", 100.0), exposure_ns: a.f32("exposure-ns", 10_000_000.0), wb: cfa.wb };
            let rep = s.add_frame(&raw_le, meta)?;
            println!("DNG CFA {}x{} cfa={} black={} white={} wb={:?} frame={:?}", cfa.width, cfa.height, cfa.cfa, cfa.black, cfa.white, cfa.wb, rep.status);
            s.finish(OutputOptions { format, jpeg_quality: quality, chroma_444: true, rotate_cw: 0 })?.bytes
        }
        DngImage::Linear(l) => {
            let mut img = vcam_engine::color::PlanarRgb { w: l.width, h: l.height, r: l.r, g: l.g, b: l.b };
            match format.as_str() {
                "png16" | "png" => encode_png16_planes(&img)?,
                _ => {
                    vcam_engine::color::grade_in_place(&mut img, &preset, lut_dir.as_deref(), None);
                    encode_jpeg_planes(&img, quality as u8, true)?
                }
            }
        }
    };
    std::fs::write(output, &out_bytes).map_err(|e| format!("cannot write {output}: {e}"))?;
    println!("DNG {} -> {} [{} bytes] in {:.1} ms", input, output, out_bytes.len(), now_ms() - t0);
    Ok(())
}

fn main() -> ExitCode {
    let args = match Args::parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    let result = match args.cmd.as_str() {
        "version" => {
            println!("vcam_engine {}", vcam_engine::engine_version());
            Ok(())
        }
        "validate" => cmd_validate(&args),
        "grade" => cmd_grade(&args),
        "burst" => cmd_burst(&args),
        "dng" => cmd_dng(&args),
        "benchmark" => cmd_benchmark(&args),
        "help" | "--help" | "-h" => {
            print!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown command '{other}'")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

#[allow(dead_code)]
fn _unused_decode_helper() {
    let _ = decode_image_rgb8;
}
