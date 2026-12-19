//! Allocation budget for settled GUI frames and zero-alloc path-matching guards (rust-hot-paths).
//! Dedicated `[[test]]` binary because it installs a counting `#[global_allocator]`.
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::Arc;
use texalith::app::App;
use texalith::cube::open::Opened;
use texalith::cube::tab::CubeTab;
use texalith::cube::{worker as cube_worker, SourceType};
use texalith::from_normal::files::Source;
use texalith::from_normal::input::Kind;
use texalith::from_normal::maps::{Gray, ParallaxReport};
use texalith::from_normal::master::MasterReport;
use texalith::from_normal::open::Opened as MatOpened;
use texalith::from_normal::settings::Settings as MatSettings;
use texalith::from_normal::worker::{self as mat_worker, Outputs};
use texalith::preview::Reply;
use texalith::preview_maps::Maps;
use texalith::rnm::blend::decode_base;
use texalith::rnm::files::Loaded;
use texalith::rnm::tab::RnmTab;
use texalith::rnm::{worker as rnm_worker, Kind as RnmKind};
use texalith::rough::signals::Prepared;
use texalith::rough::tab::{LayerState as RoughLayer, RoughTab};
use texalith::rough::{worker as rough_worker, Settings as RoughSettings};
use texalith::tab::Tab;

thread_local! {
    static CALLS: Cell<u64> = const { Cell::new(0) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
}

fn add(n: usize) {
    let _ = CALLS.try_with(|c| c.set(c.get() + 1));
    let _ = BYTES.try_with(|b| b.set(b.get() + n as u64));
}

struct Counting;
// SAFETY: forwards every call to the system allocator; only updates per-thread counters.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        add(l.size());
        // SAFETY: forwarded unchanged to `System`.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: `p` and `l` came from `System`.
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        add(n);
        // SAFETY: forwarded unchanged to `System`.
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn counted<R>(f: impl FnOnce() -> R) -> (R, u64, u64) {
    let (c0, b0) = (CALLS.with(Cell::get), BYTES.with(Cell::get));
    let r = f();
    let (c1, b1) = (CALLS.with(Cell::get), BYTES.with(Cell::get));
    (r, c1 - c0, b1 - b0)
}

fn gray(v: f32) -> Gray {
    Gray {
        width: 4,
        height: 4,
        px: vec![v; 16],
    }
}

fn src(name: &str) -> Source {
    Source {
        path: PathBuf::from(format!("C:/tex/{name}")),
        sha256: "00".into(),
    }
}

// Measured 2026-12-18 (with zero-alloc suffix matching, NameCache, sync_elsewhere, Arc preview maps):
// Material 1616, RNM 967, Cubemap 790, Roughness 1621. Budgets are measured + ~10% rounded up.
const MATERIAL_FRAME_CALLS: u64 = 1_800;
const RNM_FRAME_CALLS: u64 = 1_100;
const CUBE_FRAME_CALLS: u64 = 900;
const ROUGH_FRAME_CALLS: u64 = 1_800;

#[test]
fn path_suffix_matching_does_not_allocate_temporaries() {
    let (_, calls, _) = counted(|| {
        assert!(texalith::rnm::files::layer_of("plain_stone").is_none());
        assert!(texalith::cube::import::face_tag("plain_sky").is_none());
        assert_eq!(
            texalith::cube::import::face_tag("sky_posx"),
            Some(("sky", 0))
        );
    });
    assert_eq!(calls, 0, "expected 0 allocations, got {calls}");

    let mat_path = Path::new("rock_n.png");
    let (_, mat_calls, _) = counted(|| {
        assert_eq!(texalith::from_normal::files::base_name(mat_path), "rock");
    });
    assert!(
        mat_calls <= 1,
        "expected <= 1 allocation (return String), got {mat_calls}"
    );

    let rough_path = Path::new("rock_diffuse.png");
    let (_, rough_calls, _) = counted(|| {
        assert_eq!(texalith::rough::files::base(rough_path), "rock");
    });
    assert!(
        rough_calls <= 1,
        "expected <= 1 allocation (return String), got {rough_calls}"
    );
}

#[test]
fn settled_frames_stay_within_allocation_budget() {
    let (cmd_tx, _cmd_rx) = channel();
    let (reply_tx, reply_rx) = channel();
    let (mat_jtx, _mat_jrx) = channel();
    let (mat_otx, mat_orx) = channel();
    let (rnm_jtx, _rnm_jrx) = channel();
    let (rnm_otx, rnm_orx) = channel();
    let (cube_jtx, _cube_jrx) = channel();
    let (cube_otx, cube_orx) = channel();
    let (rough_jtx, _rough_jrx) = channel();
    let (rough_otx, rough_orx) = channel();

    let mut app = App::new(
        cmd_tx,
        reply_rx,
        "1.9.0 (AIO build 2026-10-03)".into(),
        Tab::new(mat_jtx, mat_orx),
        RnmTab::new(rnm_jtx, rnm_orx),
        CubeTab::new(cube_jtx, cube_orx),
        RoughTab::new(rough_jtx, rough_orx),
    );
    let _ = reply_tx.send(Reply::Ready {
        adapter: "TestGPU".into(),
        warp: false,
    });

    // Material tab populated.
    let mat_s = src("rock_n.png");
    app.tab.folder = mat_s.path.parent().map(PathBuf::from);
    app.tab.opened = Some(MatOpened {
        path: mat_s.path.clone(),
        source: mat_s,
        img: Arc::new(texcore::image::Rgba32F::new(4, 4, [0.5, 0.5, 1.0, 1.0])),
        kind: Kind::Normal,
        marker: None,
        sizes: vec![4],
    });
    app.tab.settings = Some(MatSettings::for_source(&Kind::Normal, (4, 4)));
    app.tab.jobs_sent = 1;
    let _ = mat_otx.send(mat_worker::Reply::Done(Box::new(Outputs {
        id: 1,
        draft: false,
        size: (4, 4),
        report: MasterReport::default(),
        match_depth: 0.9,
        height: (Arc::new(gray(0.5)), 1.0),
        parallax: Some((Arc::new(gray(0.5)), ParallaxReport::default())),
        normal: None,
        preview_normal: Arc::new(vec![[0.5, 0.5, 1.0, 1.0]; 16]),
        ao: Some(Arc::new(gray(0.8))),
        cavity: None,
        curvature: None,
        compare: None,
        preview: Some(Arc::new(Maps::from([("n", Arc::new(vec![1]))]))),
    })));

    // RNM tab populated.
    let base_s = src("rock_n.png");
    app.rnm.folder = base_s.path.parent().map(PathBuf::from);
    let img = Arc::new(texcore::image::Rgba32F::new(4, 4, [0.5, 0.5, 1.0, 1.0]));
    app.rnm.base = Some((base_s, Arc::new(decode_base(&img))));
    let uid = app
        .rnm
        .add_layer(RnmKind::Detail, &egui::Context::default());
    app.rnm
        .layers
        .iter_mut()
        .find(|l| l.uid == uid)
        .unwrap()
        .file = Some(Loaded {
        source: src("rock_detail.png"),
        img,
    });
    app.rnm.jobs_sent = 1;
    let _ = rnm_otx.send(Arc::new(rnm_worker::Output {
        id: 1,
        size: (4, 4),
        px: vec![[0.5, 0.5, 1.0, 1.0]; 16],
        preview: Some(Arc::new(Maps::from([("n", Arc::new(vec![1]))]))),
    }));

    // Cubemap tab populated.
    let cube_s = src("sky.hdr");
    app.cube.folder = cube_s.path.parent().map(PathBuf::from);
    app.cube.settings.source = Some(SourceType::Panorama);
    app.cube.opened = Some(Arc::new(Opened {
        sources: vec![cube_s],
        imgs: vec![Arc::new(texcore::image::Rgba32F::new(8, 4, [0.5; 4]))],
        detected: Some(SourceType::Panorama),
    }));
    app.cube.jobs_sent = 1;
    let faces = std::array::from_fn(|_| texcore::image::Rgba32F::new(4, 4, [0.5; 4]));
    let _ = cube_otx.send(Arc::new(cube_worker::Output {
        id: 1,
        n: 4,
        cube: texcore::cube::Cube { size: 4, faces },
        preview: Some(Arc::new(Maps::from([("e", Arc::new(vec![1]))]))),
    }));

    // Roughness tab populated.
    let alb = src("rock_d.png");
    app.rough.folder = alb.path.parent().map(PathBuf::from);
    app.rough.albedo = Some((alb, Arc::new(texcore::image::Rgba32F::new(4, 4, [0.5; 4]))));
    app.rough.layers = vec![RoughLayer {
        uid: 1,
        set: RoughSettings::default().layers[0].clone(),
        plane: None,
    }];
    app.rough.jobs_sent = 1;
    let prepared = Prepared {
        size: (4, 4),
        wrap: true,
        signals: Default::default(),
        lab: Default::default(),
        has_normal: false,
        report: None,
    };
    let _ = rough_otx.send(rough_worker::Reply::Done(Box::new(rough_worker::Output {
        id: 1,
        draft: false,
        prepared: Arc::new(prepared),
        settings: RoughSettings::default(),
        flat: [false; 5],
        rough: gray(0.6),
        mean: 0.6,
        p05: 0.6,
        p95: 0.6,
        masks: vec![],
        preview: Some(Arc::new(Maps::from([
            ("a", Arc::new(vec![1])),
            ("r", Arc::new(vec![2])),
        ]))),
    })));

    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.draw(ui), app);

    for (tab, budget) in [
        ("Material", MATERIAL_FRAME_CALLS),
        ("RNM", RNM_FRAME_CALLS),
        ("Cubemap", CUBE_FRAME_CALLS),
        ("Roughness", ROUGH_FRAME_CALLS),
    ] {
        h.get_by_role_and_label(Role::Button, tab).click();
        h.run_steps(4);
        let (_, calls, bytes) = counted(|| {
            h.step();
        });
        eprintln!("{tab} settled frame: {calls} calls, {bytes} bytes");
        assert!(
            calls <= budget,
            "{tab} settled frame used {calls} allocation calls (budget {budget})"
        );
    }
}
