//! Integration tests for the native CLI built into `texalith.exe`.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_texalith");
const CLI_BIN: &str = env!("CARGO_BIN_EXE_texalith-cli");

fn tmpdir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write_png(path: &Path, w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) {
    let im = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(f(x, y)));
    im.save(path).unwrap();
}

fn run(args: &[&str]) -> Output {
    Command::new(CLI_BIN)
        .args(args)
        .output()
        .expect("run texalith-cli binary")
}

fn run_gui_bin(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .output()
        .expect("run texalith binary")
}

fn stdout_json(out: &Output) -> Value {
    let text = String::from_utf8(out.stdout.clone()).expect("valid utf8 stdout");
    serde_json::from_str(text.trim()).unwrap_or_else(|e| {
        panic!(
            "bad JSON ({e}):\nstdout: {text}\nstderr: {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

#[test]
fn help_version_and_invalid_args() {
    for bin_run in [run as fn(&[&str]) -> Output, run_gui_bin] {
        let help = bin_run(&["--help"]);
        assert_eq!(help.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&help.stdout).contains("material"));

        let ver = bin_run(&["--version"]);
        assert_eq!(ver.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&ver.stdout).contains(env!("CARGO_PKG_VERSION")));

        let bad = bin_run(&["definitely-not-a-subcommand"]);
        assert_eq!(bad.status.code(), Some(2));
    }
}

#[test]
fn material_and_inspect_round_trip() {
    let d = tmpdir("material");
    let src = d.join("stone_n.png");
    let out = d.join("out");
    write_png(&src, 32, 32, |x, y| {
        let nx = 128.0 + 40.0 * (x as f32 * 0.4).sin();
        let ny = 128.0 + 40.0 * (y as f32 * 0.4).cos();
        [nx as u8, ny as u8, 240, 255]
    });

    let res = run(&[
        "material",
        src.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--maps",
        "parallax,ao,cavity,curvature,height",
        "--size",
        "32",
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let j = stdout_json(&res);
    assert_eq!(j["command"], "material");
    assert_eq!(j["written"].as_array().unwrap().len(), 5);

    let inspect = run(&[
        "inspect",
        out.join("stone_ao.png").to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(inspect.status.code(), Some(0));
    let ij = stdout_json(&inspect);
    assert_eq!(ij["files"][0]["is_ours"], true);
    assert_eq!(ij["files"][0]["marker"]["kind"], "ao");
}

#[test]
fn foreign_overwrite_protection_backup_and_dry_run() {
    let d = tmpdir("overwrite");
    let src = d.join("rock_n.png");
    let out = d.join("out");
    std::fs::create_dir_all(&out).unwrap();
    write_png(&src, 16, 16, |x, _| [128, 128 + (x % 8) as u8, 250, 255]);
    // Foreign file with the target output name.
    let foreign = out.join("rock_ao.png");
    write_png(&foreign, 16, 16, |_, _| [10, 20, 30, 255]);
    let orig_bytes = std::fs::read(&foreign).unwrap();

    // Dry-run without --overwrite refuses and writes nothing.
    let dry = run(&[
        "material",
        src.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--maps",
        "ao",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(dry.status.code(), Some(4));
    assert_eq!(stdout_json(&dry)["dry_run"], true);
    assert_eq!(std::fs::read(&foreign).unwrap(), orig_bytes);

    // Without --overwrite refuses with exit 4.
    let ref_run = run(&[
        "material",
        src.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--maps",
        "ao",
        "--json",
    ]);
    assert_eq!(ref_run.status.code(), Some(4));
    assert_eq!(std::fs::read(&foreign).unwrap(), orig_bytes);

    // With --overwrite writes and creates backup.
    let ow = run(&[
        "material",
        src.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--maps",
        "ao",
        "--overwrite",
        "--json",
    ]);
    assert_eq!(ow.status.code(), Some(0));
    assert!(out.join("_sdc/texalith-backup/rock_ao.png").is_file());
    assert_ne!(std::fs::read(&foreign).unwrap(), orig_bytes);

    // With --overwrite --no-backup on a fresh foreign file: no backup created.
    let out2 = d.join("out2");
    std::fs::create_dir_all(&out2).unwrap();
    write_png(&out2.join("rock_ao.png"), 16, 16, |_, _| [5, 6, 7, 255]);
    let nobak = run(&[
        "material",
        src.to_str().unwrap(),
        "-o",
        out2.to_str().unwrap(),
        "--maps",
        "ao",
        "--overwrite",
        "--no-backup",
        "--json",
    ]);
    assert_eq!(nobak.status.code(), Some(0));
    assert!(!out2.join("_sdc/texalith-backup/rock_ao.png").exists());
}

#[test]
fn rnm_layers_json_and_base_protection() {
    let d = tmpdir("rnm");
    let base = d.join("wall_n.png");
    let detail = d.join("wall_detail.png");
    write_png(&base, 16, 16, |_, _| [128, 128, 255, 255]);
    write_png(&detail, 16, 16, |x, _| {
        [(128 + (x as i32 - 8) * 4) as u8, 128, 250, 255]
    });
    let base_bytes = std::fs::read(&base).unwrap();

    let layers_file = d.join("layers.json");
    let json = serde_json::json!([{
        "kind": "detail",
        "file": detail.to_string_lossy(),
        "strength": 0.7,
        "flip": false
    }]);
    std::fs::write(&layers_file, json.to_string()).unwrap();

    // Save into same folder with --overwrite: base must still never be overwritten (writes wall_n1.png).
    let res = run(&[
        "rnm",
        base.to_str().unwrap(),
        "--layers-json",
        layers_file.to_str().unwrap(),
        "--overwrite",
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let j = stdout_json(&res);
    assert_eq!(j["layers_used"], 1);
    assert!(d.join("wall_n1.png").is_file());
    assert_eq!(std::fs::read(&base).unwrap(), base_bytes);
}

#[test]
fn cubemap_produces_marked_strip() {
    let d = tmpdir("cube");
    let src = d.join("sky.png");
    let out = d.join("out");
    write_png(&src, 64, 32, |x, y| {
        [(x * 3) as u8, (y * 6) as u8, 200, 255]
    });

    let res = run(&[
        "cubemap",
        src.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--side",
        "16",
        "--softness",
        "0.2",
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let j = stdout_json(&res);
    assert_eq!(j["face_size"], 16);
    assert!(out.join("sky_e.png").is_file());

    let insp = run(&["inspect", out.join("sky_e.png").to_str().unwrap(), "--json"]);
    let ij = stdout_json(&insp);
    assert_eq!(ij["files"][0]["width"], 96);
    assert_eq!(ij["files"][0]["height"], 16);
    assert_eq!(ij["files"][0]["marker"]["kind"], "cube");
}

#[test]
fn roughness_layers_json_round_trip() {
    let d = tmpdir("rough");
    let alb = d.join("brick_d.png");
    let norm = d.join("brick_n.png");
    let out = d.join("out");
    write_png(&alb, 32, 32, |x, _| {
        if x < 16 {
            [220, 40, 40, 255]
        } else {
            [40, 40, 220, 255]
        }
    });
    write_png(&norm, 32, 32, |x, y| {
        [
            (128.0 + (x as f32 * 0.5).sin() * 20.0) as u8,
            (128.0 + (y as f32 * 0.5).cos() * 20.0) as u8,
            245,
            255,
        ]
    });

    let layers_json = serde_json::json!([
        {
            "mask": { "kind": "colour", "rgb": [0.86, 0.16, 0.16], "tolerance": 15.0, "softness": 5.0 },
            "base": 0.3,
            "amounts": { "brightness": 0.2 }
        },
        {
            "mask": { "kind": "whole" },
            "base": 0.8,
            "amounts": { "crevices": 0.1 }
        }
    ]);
    let res = run(&[
        "roughness",
        alb.to_str().unwrap(),
        "--normal",
        norm.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--layers-json",
        &layers_json.to_string(),
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let j = stdout_json(&res);
    assert_eq!(j["command"], "roughness");
    let out_file = out.join("brick_roughness.png");
    assert!(out_file.is_file());

    let insp = run(&["inspect", out_file.to_str().unwrap(), "--json"]);
    let ij = stdout_json(&insp);
    assert_eq!(ij["files"][0]["is_ours"], true);
    assert_eq!(ij["files"][0]["marker"]["kind"], "roughness");
}

fn read_rgba16_png(path: &Path) -> (u32, u32, Vec<[u16; 4]>) {
    let bytes = std::fs::read(path).unwrap();
    let mut dec = png::Decoder::new(std::io::Cursor::new(&bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0u8; dec.output_buffer_size().unwrap()];
    let info = dec.next_frame(&mut buf).unwrap();
    let mut px = Vec::with_capacity((info.width * info.height) as usize);
    for ch in buf[..info.buffer_size()].as_chunks::<8>().0 {
        px.push([
            u16::from_be_bytes([ch[0], ch[1]]),
            u16::from_be_bytes([ch[2], ch[3]]),
            u16::from_be_bytes([ch[4], ch[5]]),
            u16::from_be_bytes([ch[6], ch[7]]),
        ]);
    }
    (info.width, info.height, px)
}

#[test]
fn rnm_writes_encoded_pixels_matching_worker_and_sanitizes_inf_and_nan() {
    let d = tmpdir("rnm_pixels");
    let flat_base = d.join("flat_n.png");
    let out = d.join("out");
    write_png(&flat_base, 16, 16, |_, _| [128, 128, 255, 255]);

    let res = run(&[
        "rnm",
        flat_base.to_str().unwrap(),
        "--no-siblings",
        "-o",
        out.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let (_, _, px) = read_rgba16_png(&out.join("flat_n.png"));
    for p in &px {
        assert!((p[0] as i32 - 32768).abs() <= 256, "flat r={}", p[0]);
        assert!((p[1] as i32 - 32768).abs() <= 256, "flat g={}", p[1]);
        assert!((p[2] as i32 - 65535).abs() <= 256, "flat b={}", p[2]);
    }

    // Detail layer matches `texalith::rnm::worker::compute`.
    let detail = d.join("flat_detail.png");
    write_png(&detail, 16, 16, |x, y| {
        [
            90u8.saturating_add((x * 5) as u8),
            160u8.saturating_sub((y * 4) as u8),
            240,
            255,
        ]
    });
    let out2 = d.join("out_detail");
    let spec = format!("detail:{}:strength=0.6", detail.display());
    let res = run(&[
        "rnm",
        flat_base.to_str().unwrap(),
        "--layer",
        &spec,
        "-o",
        out2.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let (_, _, got_px) = read_rgba16_png(&out2.join("flat_n.png"));
    let (base_img, _) = texcore::load::load_image(&flat_base).unwrap();
    let (det_img, _) = texcore::load::load_image(&detail).unwrap();
    let want = texalith::rnm::worker::compute(&texalith::rnm::worker::Job {
        id: 1,
        base: std::sync::Arc::new(texalith::rnm::blend::decode_base(&base_img)),
        layers: vec![texalith::rnm::Input {
            set: texalith::rnm::Layer {
                strength: 0.6,
                ..texalith::rnm::Layer::new(texalith::rnm::Kind::Detail)
            },
            img: std::sync::Arc::new(det_img),
            mask: None,
            ao: None,
        }],
    });
    for (g, w) in got_px.iter().zip(&want.px) {
        let wr = (w[0].clamp(0.0, 1.0) * 65535.0).round() as u16;
        let wg = (w[1].clamp(0.0, 1.0) * 65535.0).round() as u16;
        let wb = (w[2].clamp(0.0, 1.0) * 65535.0).round() as u16;
        assert!((g[0] as i32 - wr as i32).abs() <= 1);
        assert!((g[1] as i32 - wg as i32).abs() <= 1);
        assert!((g[2] as i32 - wb as i32).abs() <= 1);
    }

    // 0-layer EXR base with +Inf R/G sanitizes to 0.0 -> decode_base [-1,-1,0] -> unit [-sqrt(1/2),-sqrt(1/2),0] -> 9597.
    let inf_exr = d.join("inf_n.exr");
    let mut img = image::Rgba32FImage::from_pixel(4, 4, image::Rgba([0.5, 0.5, 1.0, 1.0]));
    img.put_pixel(0, 0, image::Rgba([f32::INFINITY, f32::INFINITY, 1.0, 1.0]));
    img.save(&inf_exr).unwrap();
    let out3 = d.join("out_inf");
    let res = run(&[
        "rnm",
        inf_exr.to_str().unwrap(),
        "--no-siblings",
        "-o",
        out3.to_str().unwrap(),
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let (_, _, inf_px) = read_rgba16_png(&out3.join("inf_n.png"));
    assert_eq!(inf_px[0][0], 9597);
    assert_eq!(inf_px[0][1], 9597);
    assert_eq!(inf_px[0][2], 32768);

    // Invalid strength / ao_power in --layers-json exit 2.
    let bad_s = serde_json::json!([{ "kind": "detail", "file": detail, "strength": -1.0 }]);
    let bad_p = serde_json::json!([{ "kind": "bent", "file": detail, "ao_power": -1.0 }]);
    assert_eq!(
        run(&[
            "rnm",
            flat_base.to_str().unwrap(),
            "--layers-json",
            &bad_s.to_string(),
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run(&[
            "rnm",
            flat_base.to_str().unwrap(),
            "--layers-json",
            &bad_p.to_string(),
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );

    // Inspect non-PNG EXR reports marker null, is_ours false.
    let insp = run(&["inspect", inf_exr.to_str().unwrap(), "--json"]);
    assert_eq!(insp.status.code(), Some(0));
    let ij = stdout_json(&insp);
    assert_eq!(ij["files"][0]["is_ours"], false);
    assert!(ij["files"][0]["marker"].is_null());
}

#[test]
fn cli_negative_flags_dry_run_nan_and_parity_checks() {
    let d = tmpdir("parity");
    let stone = d.join("stone_n.png");
    let alb = d.join("brick_d.png");
    write_png(&stone, 16, 16, |_, _| [128, 128, 255, 255]);
    write_png(&alb, 16, 16, |x, _| {
        [if x < 8 { 200 } else { 50 }, 80, 60, 255]
    });

    // 6-face cubemap + invalid override + kebab-case source_type.
    for tag in ["posx", "negx", "posy", "negy", "posz", "negz"] {
        write_png(&d.join(format!("sky_{tag}.png")), 16, 16, |_, _| {
            [100, 120, 200, 255]
        });
    }
    let out_cube = d.join("out_cube");
    let res = run(&[
        "cubemap",
        d.join("sky_posx.png").to_str().unwrap(),
        "--side",
        "16",
        "--yaw",
        "-90",
        "--brightness",
        "-0.5",
        "--horizon",
        "-10",
        "--rolloff",
        "-o",
        out_cube.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let cj = stdout_json(&res);
    assert_eq!(cj["source_type"], "faces");
    let insp = stdout_json(&run(&[
        "inspect",
        out_cube.join("sky_e.png").to_str().unwrap(),
        "--json",
    ]));
    assert_eq!(insp["files"][0]["marker"]["settings"]["rolloff"], 4.0);

    // Invalid override on 6 faces and --white-point without --rolloff fail.
    assert_eq!(
        run(&[
            "cubemap",
            d.join("sky_posx.png").to_str().unwrap(),
            "--source-type",
            "photo",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run(&[
            "cubemap",
            d.join("sky_posx.png").to_str().unwrap(),
            "--white-point",
            "8",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );
    // --brightness must not swallow --yaw.
    assert_eq!(
        run(&[
            "cubemap",
            d.join("sky_posx.png").to_str().unwrap(),
            "--brightness",
            "--yaw",
            "10",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );

    // Negative roughness flags + conflict checks + bottom Whole invariant.
    let res = run(&[
        "roughness",
        alb.to_str().unwrap(),
        "--brightness",
        "-0.2",
        "--edges-amount",
        "-0.3",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    assert_eq!(
        run(&[
            "roughness",
            alb.to_str().unwrap(),
            "--normal",
            stone.to_str().unwrap(),
            "--no-normal",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );
    let bad_whole = r#"[{"mask":{"kind":"colour","rgb":[0.5,0.2,0.2]},"base":0.4}]"#;
    assert_eq!(
        run(&[
            "roughness",
            alb.to_str().unwrap(),
            "--layers-json",
            bad_whole,
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );
    let whole_ok = r#"[{"mask":{"kind":"whole"},"base":0.4}]"#;
    assert_eq!(
        run(&[
            "roughness",
            alb.to_str().unwrap(),
            "--layers-json",
            whole_ok,
            "--base",
            "0.5",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );

    // --dry-run does not create -o directory, and clears written/unchanged on refusal.
    let ghost = d.join("never_created");
    assert_eq!(
        run(&[
            "material",
            stone.to_str().unwrap(),
            "--maps",
            "ao",
            "-o",
            ghost.to_str().unwrap(),
            "--dry-run"
        ])
        .status
        .code(),
        Some(0)
    );
    assert!(!ghost.exists());
    let ref_dir = d.join("ref_dir");
    std::fs::create_dir_all(&ref_dir).unwrap();
    write_png(&ref_dir.join("stone_ao.png"), 4, 4, |_, _| [1, 2, 3, 255]);
    let dr = run(&[
        "material",
        stone.to_str().unwrap(),
        "--maps",
        "ao,curvature",
        "-o",
        ref_dir.to_str().unwrap(),
        "--dry-run",
        "--json",
    ]);
    assert_eq!(dr.status.code(), Some(4));
    let dj = stdout_json(&dr);
    assert_eq!(dj["written"], serde_json::json!([]));
    assert_eq!(dj["unchanged"], serde_json::json!([]));

    // NaN / Inf CLI float flags rejected with exit 2.
    assert_eq!(
        run(&[
            "material",
            stone.to_str().unwrap(),
            "--depth",
            "NaN",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run(&[
            "cubemap",
            d.join("sky_posx.png").to_str().unwrap(),
            "--yaw",
            "inf",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run(&[
            "roughness",
            alb.to_str().unwrap(),
            "--base",
            "NaN",
            "--dry-run"
        ])
        .status
        .code(),
        Some(2)
    );

    // Bare relative filenames work from inside texture folder and exclude base from siblings.
    write_png(&d.join("rock_n.png"), 16, 16, |_, _| [128, 128, 255, 255]);
    write_png(&d.join("rock_detail.png"), 16, 16, |_, _| {
        [140, 128, 250, 255]
    });
    write_png(&d.join("rock_d.png"), 16, 16, |_, _| [120, 100, 90, 255]);
    let out_bare = d.join("out_bare");
    let rnm_b = Command::new(CLI_BIN)
        .current_dir(&d)
        .args([
            "rnm",
            "rock_n.png",
            "-o",
            out_bare.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(rnm_b.status.code(), Some(0));
    assert_eq!(stdout_json(&rnm_b)["layers_used"], 1);
    let rough_b = Command::new(CLI_BIN)
        .current_dir(&d)
        .args([
            "roughness",
            "rock_d.png",
            "-o",
            out_bare.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(rough_b.status.code(), Some(0));
    assert!(stdout_json(&rough_b)["normal"].is_string());
    let cube_b = Command::new(CLI_BIN)
        .current_dir(&d)
        .args([
            "cubemap",
            "sky_posx.png",
            "--side",
            "16",
            "-o",
            out_bare.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(cube_b.status.code(), Some(0));
    assert_eq!(stdout_json(&cube_b)["source_type"], "faces");
}
