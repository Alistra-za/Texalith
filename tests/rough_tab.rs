//! The Roughness column. Most tests run a real worker thread; `rig_fake` reads the jobs and answers by hand.
//! Fixtures are small 16-bit PNGs in a temp folder.
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use texalith::from_normal::maps::Gray;
use texalith::from_normal::master::Edges;
use texalith::marker::{self, MapKind};
use texalith::rough::signals::Prepared;
use texalith::rough::tab::{Place, RoughTab, OPEN_ALBEDO, PRESET};
use texalith::rough::view::Show;
use texalith::rough::worker::{self, Job, Output, Reply};
use texalith::rough::{Mask, Settings, DARK_RECESSED};
use texalith::tab::COLUMN_WIDTH;

const EMPTY: &str = "Open an albedo (the colour map) to make a roughness map from it.";
const WORKING: &str = "Making the roughness map…";
const STRETCHED: &str = "The normal has another shape than the albedo, so it is stretched to fit.";
const NEEDS_NORMAL: &str = "Height, Edges and Crevices need a normal map.";

type H = Harness<'static, RoughTab>;

fn column(ui: &mut egui::Ui, tab: &mut RoughTab) {
    tab.drain();
    egui::Panel::left("column")
        .resizable(false)
        .exact_size(COLUMN_WIDTH)
        .show(ui, |ui| tab.draw_column(ui));
}

fn rig() -> H {
    let (jobs, replies) = worker::spawn(|| {});
    Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .build_ui_state(column, RoughTab::new(jobs, replies))
}

/// The other ends of a column that has no worker.
struct Fake {
    jobs: Receiver<Job>,
    replies: Sender<Reply>,
}

fn rig_fake() -> (H, Fake) {
    let (job_tx, job_rx) = channel();
    let (reply_tx, reply_rx) = channel();
    let h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .build_ui_state(column, RoughTab::new(job_tx, reply_rx));
    (
        h,
        Fake {
            jobs: job_rx,
            replies: reply_tx,
        },
    )
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("texalith-rough-tab-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A `w` x `h` 16-bit RGBA PNG from `f` (0..1 per channel).
fn png_sized(dir: &Path, name: &str, w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 4]) -> PathBuf {
    let p = dir.join(name);
    image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_fn(w, h, |x, y| {
        image::Rgba(f(x, y).map(|v| (v * 65535.0).round() as u16))
    })
    .save(&p)
    .unwrap();
    p
}

fn png(dir: &Path, name: &str, f: impl Fn(u32, u32) -> [f32; 4]) -> PathBuf {
    png_sized(dir, name, 16, 16, f)
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// A PNG whose header says `w` x `h` and whose data is a 16 x 16 image: it can be measured, not decoded.
fn png_claiming(dir: &Path, name: &str, w: u32, h: u32) -> PathBuf {
    let p = png(dir, name, |_, _| [0.5, 0.5, 0.5, 1.0]);
    let mut b = std::fs::read(&p).unwrap();
    // 8 bytes of signature, then the IHDR chunk: length, type, width, height, 5 more bytes, CRC of type and data.
    assert_eq!(&b[12..16], b"IHDR");
    b[16..20].copy_from_slice(&w.to_be_bytes());
    b[20..24].copy_from_slice(&h.to_be_bytes());
    let crc = crc32(&b[12..29]);
    b[29..33].copy_from_slice(&crc.to_be_bytes());
    std::fs::write(&p, b).unwrap();
    p
}

/// An albedo that is brighter to the right.
fn gradient(dir: &Path, name: &str) -> PathBuf {
    png(dir, name, |x, _| {
        [
            0.2 + 0.04 * x as f32,
            0.2 + 0.04 * x as f32,
            0.2 + 0.04 * x as f32,
            1.0,
        ]
    })
}

/// A 64 x 64 normal with waves in it.
fn normal(dir: &Path, name: &str) -> PathBuf {
    png_sized(dir, name, 64, 64, |x, y| {
        let (u, v) = (
            x as f32 * std::f32::consts::TAU / 64.0,
            y as f32 * std::f32::consts::TAU / 64.0,
        );
        [
            0.5 + 0.2 * (2.0 * u).cos(),
            0.5 + 0.2 * (3.0 * v).cos(),
            0.9,
            1.0,
        ]
    })
}

/// Runs frames until no file is loading and the newest job's full map has arrived.
fn settle(h: &mut H) {
    for _ in 0..3000 {
        h.run_steps(1);
        let t = h.state();
        let done = t.jobs_sent == 0
            || t.outputs
                .as_ref()
                .is_some_and(|o| o.id == t.jobs_sent && !o.draft);
        if !t.busy() && done {
            h.run_steps(2);
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the tab never settled");
}

/// Runs frames until `done` says so.
fn until(h: &mut H, what: &str, done: impl Fn(&RoughTab) -> bool) {
    for _ in 0..3000 {
        h.run_steps(1);
        if done(h.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never: {what}");
}

fn open(h: &mut H, p: &Path) {
    let ctx = h.ctx.clone();
    h.state_mut().open_albedo(p.to_path_buf(), &ctx);
    settle(h);
}

fn fill(h: &mut H, place: Place, p: &Path) {
    let ctx = h.ctx.clone();
    h.state_mut().fill(place, p.to_path_buf(), &ctx);
    settle(h);
}

/// Opens on a column with no worker and waits for the file, and the normal beside it, to be read.
fn open_fake(h: &mut H, p: &Path) {
    let ctx = h.ctx.clone();
    h.state_mut().open_albedo(p.to_path_buf(), &ctx);
    until(h, "the files are read", |t| !t.busy());
    h.run_steps(2);
}

fn press(h: &mut H, label: &str) {
    h.get_by_role_and_label(Role::Button, label)
        .click_accesskit();
    h.run_steps(2);
    let start = std::time::Instant::now();
    while h.state().saving.is_some() {
        assert!(start.elapsed().as_secs() < 300, "the save never finished");
        std::thread::sleep(Duration::from_millis(2));
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn shown(h: &H, text: &str) -> bool {
    h.query_by_label(text).is_some()
}

fn off(h: &H, role: Role, label: &str) -> bool {
    h.get_by_role_and_label(role, label)
        .accesskit_node()
        .is_disabled()
}

fn out(h: &H) -> Arc<Output> {
    h.state().outputs.clone().expect("an output")
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len() as f32
}

fn variance(v: &[f32]) -> f32 {
    let m = mean(v);
    mean(&v.iter().map(|x| (x - m).powi(2)).collect::<Vec<_>>())
}

fn err(h: &H) -> String {
    match &h.state().status {
        Some(Err(e)) => e.clone(),
        other => panic!("no error in the status: {other:?}"),
    }
}

fn albedo_name(t: &RoughTab) -> Option<String> {
    t.albedo
        .as_ref()
        .map(|(s, _)| s.path.file_name().unwrap().to_string_lossy().into_owned())
}

/// An output a worker could have sent for a 16 x 16 albedo with one layer.
fn fake_output(id: u64, draft: bool) -> Reply {
    let prepared = Prepared {
        size: (16, 16),
        wrap: true,
        signals: Default::default(),
        lab: Default::default(),
        has_normal: false,
        report: None,
    };
    Reply::Done(Box::new(Output {
        id,
        draft,
        prepared: Arc::new(prepared),
        settings: Settings::default(),
        flat: [false; 5],
        rough: Gray {
            width: 16,
            height: 16,
            px: vec![0.6; 256],
        },
        mean: 0.6,
        p05: 0.6,
        p95: 0.6,
        masks: vec![(1, None)],
        preview: None,
    }))
}

fn sent(f: &Fake) -> Vec<Job> {
    f.jobs.try_iter().collect()
}

#[test]
fn the_empty_tab_says_what_to_open() {
    let mut h = rig();
    h.run_steps(2);
    assert!(shown(&h, EMPTY));
    h.get_by_role_and_label(Role::Button, OPEN_ALBEDO);
    assert!(h.query_by_role_and_label(Role::Button, "Save").is_none());
    assert_eq!(h.query_all_by_role(Role::Slider).count(), 0);
}

#[test]
fn an_albedo_gives_a_flat_map_at_0_6() {
    let d = temp("flat");
    let mut h = rig();
    open(&mut h, &gradient(&d, "rock.png"));
    let o = out(&h);
    assert_eq!((o.rough.width, o.rough.height), (16, 16));
    assert!(o.rough.px.iter().all(|&v| v == 0.6));
    assert!(shown(
        &h,
        "Mean 0.60. 90 % of the map is between 0.60 and 0.60."
    ));
    assert_eq!(h.state().layers.len(), 1);
    assert!(shown(&h, "Layer 1: Whole texture"));
    assert!(shown(&h, "16 × 16"));
    assert!(!shown(&h, EMPTY) && !shown(&h, WORKING));
    assert!(!off(&h, Role::Button, "Save"));
}

#[test]
fn the_normal_beside_the_albedo_is_read() {
    let d = temp("sibling");
    let a = gradient(&d, "rock.png");
    let n = normal(&d, "rock_n.png");
    let mut h = rig();
    open(&mut h, &a);
    assert_eq!(
        h.state().normal.as_ref().map(|(s, _)| s.path.clone()),
        Some(n)
    );
    assert!(out(&h).prepared.has_normal);
    assert!(
        h.query_by_label_contains("Green: ").is_some(),
        "the green that was used is said"
    );
    assert!(shown(&h, "rock_n.png"));
    assert!(!shown(&h, NEEDS_NORMAL));
    // Clearing it makes the map again without one.
    press(&mut h, "Clear normal");
    settle(&mut h);
    assert!(h.state().normal.is_none() && !out(&h).prepared.has_normal);
    assert!(shown(&h, "No normal"));
}

#[test]
fn rows_without_a_signal_are_off() {
    let d = temp("off");
    let mut h = rig();
    open(&mut h, &gradient(&d, "rock.png"));
    for row in ["Layer 1 height", "Layer 1 edges", "Layer 1 crevices"] {
        assert!(off(&h, Role::Slider, row), "{row}");
    }
    for row in ["Layer 1 base", "Layer 1 brightness"] {
        assert!(!off(&h, Role::Slider, row), "{row}");
    }
    assert!(shown(&h, NEEDS_NORMAL));
    // A smooth 16 texel gradient has no grain: its blur at width / 256 is the gradient itself.
    assert!(off(&h, Role::Slider, "Layer 1 fine detail"));
    assert!(shown(&h, "This texture has no range in Fine detail."));
    // One flat colour has nothing to read at all.
    let e = temp("off-flat");
    open(&mut h, &png(&e, "plain.png", |_, _| [0.4, 0.3, 0.2, 1.0]));
    assert!(shown(
        &h,
        "This texture has no range in Brightness, Fine detail."
    ));
    assert!(
        off(&h, Role::Slider, "Layer 1 brightness") && off(&h, Role::Slider, "Layer 1 fine detail")
    );
    assert!(!off(&h, Role::Slider, "Layer 1 base"));
    // With a normal the three shape rows are on.
    let f = temp("off-normal");
    normal(&f, "rock_n.png");
    open(&mut h, &gradient(&f, "rock.png"));
    for row in ["Layer 1 height", "Layer 1 edges", "Layer 1 crevices"] {
        assert!(!off(&h, Role::Slider, row), "{row}");
    }
    assert!(!shown(&h, NEEDS_NORMAL));
}

#[test]
fn base_and_the_amounts_move_the_map() {
    let d = temp("move");
    let mut h = rig();
    open(&mut h, &gradient(&d, "rock.png"));
    h.state_mut().layers[0].set.base = 0.3;
    settle(&mut h);
    assert!((out(&h).mean - 0.3).abs() < 1e-4);
    assert!(out(&h).rough.px.iter().all(|&v| (v - 0.3).abs() < 1e-6));
    h.state_mut().layers[0].set.amounts.brightness = 1.0;
    settle(&mut h);
    let o = out(&h);
    assert!(variance(&o.rough.px) > 1e-4, "{}", variance(&o.rough.px));
    assert!((o.mean - 0.3).abs() < 1e-3, "{}", o.mean);
    // Brighter is rougher with the amount to the right.
    assert!(o.rough.px[15] > o.rough.px[0]);
    // The whole-map rows reach the map too.
    h.state_mut().highest = 0.25;
    settle(&mut h);
    assert!(out(&h).rough.px.iter().all(|&v| v <= 0.25));
}

#[test]
fn the_preset_sets_the_fitted_amounts() {
    let d = temp("preset");
    let mut h = rig();
    open(&mut h, &gradient(&d, "rock.png"));
    h.state_mut().layers[0].set.base = 0.45;
    settle(&mut h);
    press(&mut h, &format!("{PRESET}, layer 1"));
    settle(&mut h);
    let set = h.state().layers[0].set.clone();
    assert_eq!((set.base, set.amounts), (0.45, DARK_RECESSED));
    assert_eq!(out(&h).settings.layers[0].amounts, DARK_RECESSED);
}

#[test]
fn a_held_slider_shows_a_draft_and_save_waits_for_the_full_map() {
    let d = temp("held");
    let (mut h, fake) = rig_fake();
    open_fake(&mut h, &gradient(&d, "rock.png"));
    let first = sent(&fake);
    assert_eq!((first.len(), first[0].draft), (1, false));
    fake.replies
        .send(fake_output(h.state().jobs_sent, false))
        .unwrap();
    h.run_steps(2);
    assert!(!off(&h, Role::Button, "Save"));
    let c = h
        .get_by_role_and_label(Role::Slider, "Layer 1 base")
        .rect()
        .center();
    h.hover_at(c);
    h.step();
    h.drag_at(c);
    h.step();
    h.hover_at(c + egui::vec2(30.0, 0.0));
    h.run_steps(2);
    let during = sent(&fake);
    assert!(
        during.iter().any(|j| j.draft),
        "a draft while the slider is held"
    );
    // A draft for the newest job is shown, and it is not for saving.
    fake.replies
        .send(fake_output(h.state().jobs_sent, true))
        .unwrap();
    h.run_steps(1);
    assert!(out(&h).draft);
    assert!(off(&h, Role::Button, "Save"));
    h.drop_at(c + egui::vec2(30.0, 0.0));
    h.run_steps(2);
    let last = sent(&fake).pop().expect("a job on release");
    assert!(!last.draft);
    assert_eq!(last.layers[0].set.base, h.state().layers[0].set.base);
    assert!(last.layers[0].set.base > 0.6);
    assert!(
        off(&h, Role::Button, "Save"),
        "the full map is not here yet"
    );
    fake.replies
        .send(fake_output(h.state().jobs_sent, false))
        .unwrap();
    h.run_steps(2);
    assert!(!off(&h, Role::Button, "Save"));
    assert!(sent(&fake).is_empty(), "the full map asks for nothing more");
}

#[test]
fn save_writes_the_marked_png() {
    let d = temp("save");
    let a = gradient(&d, "rock_d.png");
    let mut h = rig();
    open(&mut h, &a);
    press(&mut h, "Save");
    let saved = d.join("rock_roughness.png");
    let bytes = std::fs::read(&saved).expect("the file was written");
    let m = marker::read(&bytes).expect("a marker");
    assert_eq!(m.kind, MapKind::Roughness);
    assert_eq!(PathBuf::from(&m.source_path), a);
    assert_eq!(m.settings["layers"][0]["base"], 0.6);
    assert_eq!(m.settings["layers"][0]["mask"]["kind"], "whole");
    assert_eq!(m.settings["edges"], "repeats");
    assert!(m.settings["normal"].is_null());
    let px = image::open(&saved).unwrap().to_luma16();
    assert_eq!(
        (px.width(), px.height(), px.get_pixel(0, 0).0[0]),
        (16, 16, 39321)
    );
    assert!(
        matches!(&h.state().status, Some(Ok(s)) if s.starts_with("Saved rock_roughness.png to ")),
        "{:?}",
        h.state().status
    );
}

#[test]
fn a_file_over_8192_is_refused() {
    let d = temp("big");
    let big = png_sized(&d, "big.png", 8193, 1, |_, _| [0.5, 0.5, 0.5, 1.0]);
    let mut h = rig();
    open(&mut h, &big);
    assert_eq!(err(&h), "big.png is 8193x1; the Roughness tab reads files up to 8192 on a side, so resize it first.");
    assert!(h.state().albedo.is_none() && h.state().jobs_sent == 0);
    // With no albedo there is no Save area, so the line shows under the open button.
    assert!(shown(&h, &err(&h)));
    // The header is enough: a file that claims 9000 x 9000 is refused for its size and never decoded (decoding this
    // one fails, and a real one of that size is over a gigabyte in memory).
    open(&mut h, &png_claiming(&d, "huge.png", 9000, 9000));
    assert_eq!(err(&h), "huge.png is 9000x9000; the Roughness tab reads files up to 8192 on a side, so resize it first.");
    // As a normal it is refused too, and the map on screen stays.
    open(&mut h, &gradient(&d, "rock.png"));
    let before = h.state().jobs_sent;
    fill(&mut h, Place::Normal, &big);
    assert!(err(&h).starts_with("big.png is 8193x1"));
    assert!(h.state().normal.is_none());
    assert_eq!((h.state().jobs_sent, out(&h).id), (before, before));
}

#[test]
fn an_msn_normal_is_refused() {
    let d = temp("msn");
    let mut h = rig();
    open(&mut h, &gradient(&d, "rock.png"));
    let before = out(&h).id;
    let (ctx, msn) = (h.ctx.clone(), normal(&d, "x_msn.png"));
    h.state_mut().fill(Place::Normal, msn, &ctx);
    assert!(
        !h.state().busy(),
        "refused by its name, before anything is read"
    );
    settle(&mut h);
    assert_eq!(err(&h), "x_msn.png is a model-space normal (_msn); the Roughness tab reads tangent-space normals only.");
    assert!(h.state().normal.is_none());
    assert_eq!(out(&h).id, before);
}

#[test]
fn a_normal_of_another_shape_says_it_is_stretched() {
    let d = temp("stretched");
    let mut h = rig();
    open(&mut h, &gradient(&d, "rock.png"));
    fill(
        &mut h,
        Place::Normal,
        &png_sized(&d, "wide.png", 32, 16, |_, _| [0.5, 0.5, 1.0, 1.0]),
    );
    assert!(h.state().normal.is_some());
    assert!(shown(&h, STRETCHED));
    fill(
        &mut h,
        Place::Normal,
        &png_sized(&d, "square.png", 32, 32, |_, _| [0.5, 0.5, 1.0, 1.0]),
    );
    assert!(!shown(&h, STRETCHED));
}

#[test]
fn a_second_albedo_drops_the_first_ones_result() {
    // The first set is large enough that its job is still running when the second albedo lands. The second has a
    // normal beside it, so its own first job waits: nothing but the first one's reply could show in between.
    let (da, db) = (temp("second-a"), temp("second-b"));
    let a = png_sized(&da, "rock.png", 1024, 1024, |x, y| {
        [(x % 97) as f32 / 97.0, (y % 89) as f32 / 89.0, 0.5, 1.0]
    });
    png_sized(&da, "rock_n.png", 1024, 1024, |x, y| {
        [
            0.5 + 0.2 * (x as f32 / 9.0).cos(),
            0.5 + 0.2 * (y as f32 / 7.0).cos(),
            0.9,
            1.0,
        ]
    });
    let b = gradient(&db, "moss.png");
    normal(&db, "moss_n.png");
    let mut h = rig();
    let ctx = h.ctx.clone();
    h.state_mut().open_albedo(a, &ctx);
    until(&mut h, "the first albedo's job is out", |t| t.running());
    h.state_mut().open_albedo(b, &ctx);
    let mut accepted = false;
    for _ in 0..6000 {
        h.run_steps(1);
        let t = h.state();
        if albedo_name(t).as_deref() == Some("moss.png") {
            if let Some(o) = &t.outputs {
                assert_eq!(
                    o.prepared.size,
                    (16, 16),
                    "the first albedo's map showed on the second"
                );
            }
            if !accepted {
                accepted = true;
                assert!(t.outputs.is_none());
                assert!(off(&h, Role::Button, "Save"));
            }
            let t = h.state();
            if !t.busy() && t.outputs.as_ref().is_some_and(|o| o.id == t.jobs_sent) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(accepted, "the second albedo never landed");
    // Long enough for the first job's reply, had it not been dropped.
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(25));
        h.run_steps(1);
        assert_eq!(out(&h).prepared.size, (16, 16));
    }
    assert!(out(&h).prepared.has_normal);
    assert!(!off(&h, Role::Button, "Save"));
}

#[test]
fn a_new_albedo_resets_the_recipe() {
    let d = temp("reset");
    let mut h = rig();
    open(&mut h, &gradient(&d, "rock.png"));
    {
        let t = h.state_mut();
        (t.layers[0].set.base, t.soften, t.lowest, t.highest, t.edges) =
            (0.2, 3.0, 0.1, 0.9, Edges::DoesNotRepeat);
    }
    settle(&mut h);
    assert!(!out(&h).prepared.wrap);
    let e = temp("reset-other");
    open(&mut h, &gradient(&e, "moss.png"));
    let t = h.state();
    assert_eq!(
        (
            t.layers.len(),
            t.layers[0].set.base,
            t.soften,
            t.lowest,
            t.highest,
            t.edges
        ),
        (1, 0.6, 0.0, 0.0, 1.0, Edges::Repeats)
    );
    assert_eq!(t.folder.as_deref(), Some(e.as_path()));
    assert!(out(&h).prepared.wrap && out(&h).rough.px.iter().all(|&v| v == 0.6));
}

#[test]
fn an_open_with_a_normal_beside_it_sends_one_job() {
    let (mut h, fake) = rig_fake();
    let d = temp("one-job");
    normal(&d, "rock_n.png");
    open_fake(&mut h, &gradient(&d, "rock.png"));
    let jobs = sent(&fake);
    assert_eq!(jobs.len(), 1, "a set with a normal is prepared once");
    assert!(jobs[0].normal.is_some() && !jobs[0].draft);
    // An albedo alone sends its job at once.
    let e = temp("one-job-alone");
    open_fake(&mut h, &gradient(&e, "moss.png"));
    let jobs = sent(&fake);
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].normal.is_none());
    // A second set with a normal is prepared once too: the job waits for the normal again.
    let g = temp("one-job-again");
    normal(&g, "wood_n.png");
    open_fake(&mut h, &gradient(&g, "wood.png"));
    let jobs = sent(&fake);
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].normal.is_some());
    // A normal beside it that cannot be read: the line names it, and the map is made without it.
    let f = temp("one-job-broken");
    std::fs::write(f.join("bark_n.png"), b"not a png").unwrap();
    open_fake(&mut h, &gradient(&f, "bark.png"));
    let jobs = sent(&fake);
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].normal.is_none());
    assert!(
        err(&h).starts_with("Could not read bark_n.png"),
        "{}",
        err(&h)
    );
}

#[test]
fn the_column_says_it_is_working_until_the_first_map() {
    let (mut h, fake) = rig_fake();
    let d = temp("working");
    open_fake(&mut h, &gradient(&d, "rock.png"));
    assert!(shown(&h, WORKING));
    assert!(off(&h, Role::Button, "Save"));
    fake.replies
        .send(fake_output(h.state().jobs_sent, false))
        .unwrap();
    h.run_steps(2);
    assert!(!shown(&h, WORKING));
    // A later job is not the first map: the old one stays on screen while it runs.
    h.state_mut().layers[0].set.base = 0.3;
    h.run_steps(2);
    assert!(h.state().running() && !shown(&h, WORKING));
}

/// A 16 x 16 albedo: the left half red, the right half blue.
fn halves(dir: &Path) -> PathBuf {
    png(dir, "rock.png", |x, _| {
        if x < 8 {
            [0.8, 0.2, 0.2, 1.0]
        } else {
            [0.2, 0.2, 0.8, 1.0]
        }
    })
}

/// A mask that is white on the left half.
fn left(dir: &Path, name: &str) -> PathBuf {
    png(dir, name, |x, _| {
        if x < 8 {
            [1.0; 4]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        }
    })
}

/// The map at texel (`x`, 8).
fn at(h: &H, x: usize) -> f32 {
    out(h).rough.px[8 * 16 + x]
}

fn uids(h: &H) -> Vec<u64> {
    h.state().layers.iter().map(|l| l.uid).collect()
}

fn layer_mut(h: &mut H, uid: u64) -> &mut texalith::rough::Layer {
    &mut h
        .state_mut()
        .layers
        .iter_mut()
        .find(|l| l.uid == uid)
        .expect("the layer")
        .set
}

/// `halves` open with the bottom layer at Base 0.2.
fn two_materials(name: &str) -> (H, PathBuf) {
    let d = temp(name);
    let mut h = rig();
    open(&mut h, &halves(&d));
    h.state_mut().layers[0].set.base = 0.2;
    settle(&mut h);
    (h, d)
}

/// A colour layer on the red half at Base 0.9, with a hard edge.
fn red_layer(h: &mut H) -> u64 {
    let uid = h.state_mut().add_colour_layer();
    let l = layer_mut(h, uid);
    (l.base, l.mask) = (
        0.9,
        Mask::Colour {
            rgb: [0.8, 0.2, 0.2],
            tolerance: 10.0,
            softness: 0.0,
        },
    );
    settle(h);
    uid
}

/// An image layer with `mask` at Base 0.9.
fn image_layer(h: &mut H, mask: &Path) -> u64 {
    let uid = h.state_mut().add_image_layer();
    layer_mut(h, uid).base = 0.9;
    fill(h, Place::Mask(uid), mask);
    uid
}

#[test]
fn a_new_layer_goes_on_top_and_changes_nothing() {
    let d = temp("add");
    let mut h = rig();
    open(&mut h, &halves(&d));
    h.state_mut().layers[0].set.base = 0.3;
    settle(&mut h);
    let (bottom, sent) = (uids(&h)[0], h.state().jobs_sent);
    let uid = h.state_mut().add_colour_layer();
    settle(&mut h);
    assert_eq!(uids(&h), [uid, bottom]);
    let top = h.state().layers[0].set.clone();
    assert_eq!(
        (top.base, top.mask),
        (
            0.3,
            Mask::Colour {
                rgb: [0.5, 0.5, 0.5],
                tolerance: 10.0,
                softness: 10.0
            }
        )
    );
    assert_eq!(h.state().jobs_sent, sent + 1, "the new layer is mixed");
    assert!(out(&h).rough.px.iter().all(|&v| v == 0.3));
    assert!(shown(&h, "Layer 1: Colour") && shown(&h, "Layer 2: Whole texture"));
    // An image layer starts the same way, with no file.
    let image = h.state_mut().add_image_layer();
    settle(&mut h);
    assert_eq!(uids(&h), [image, uid, bottom]);
    assert_eq!(
        h.state().layers[0].set.mask,
        Mask::Image {
            invert: false,
            metal: false
        }
    );
    assert!(shown(&h, "Layer 1: Mask image") && shown(&h, "No mask"));
    assert!(out(&h).rough.px.iter().all(|&v| v == 0.3));
}

#[test]
fn add_layer_offers_a_colour_and_a_mask_image() {
    let (mut h, _d) = two_materials("menu");
    h.get_by_role_and_label(Role::Button, "Add layer").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "By mask image…");
    h.get_by_role_and_label(Role::Button, "By colour").click();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!(h.state().layers.len(), 2);
    assert!(matches!(h.state().layers[0].set.mask, Mask::Colour { .. }));
    // The next click on the 2D albedo sets its colour, and the window is asked for the 2D view.
    assert_eq!(h.state().picking, Some(uids(&h)[0]));
    assert!(h.state_mut().take_flat());
}

#[test]
fn a_colour_layer_covers_its_colour() {
    let (mut h, _d) = two_materials("colour");
    red_layer(&mut h);
    assert_eq!((at(&h, 2), at(&h, 13)), (0.9, 0.2));
    // Its rows are there under their own names.
    for row in [
        "Layer 1 tolerance",
        "Layer 1 softness",
        "Layer 1 base",
        "Layer 2 base",
    ] {
        h.get_by_role_and_label(Role::Slider, row);
    }
    h.get_by_label("Colour of layer 1");
    // Showing the colour does not round it to 8 bits: a colour picked from the 2D view stays as picked.
    let picked = Mask::Colour {
        rgb: [0.8003, 0.2001, 0.1999],
        tolerance: 10.0,
        softness: 0.0,
    };
    h.state_mut().layers[0].set.mask = picked.clone();
    settle(&mut h);
    assert_eq!(h.state().layers[0].set.mask, picked);
}

#[test]
fn an_image_layer_covers_the_white_of_its_mask_and_invert_swaps_it() {
    let (mut h, d) = two_materials("image");
    let uid = image_layer(&mut h, &left(&d, "mask.png"));
    assert_eq!((at(&h, 2), at(&h, 13)), (0.9, 0.2));
    assert!(shown(&h, "mask.png"));
    h.get_by_role_and_label(Role::CheckBox, "Invert mask of layer 1")
        .click_accesskit();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!(
        h.state().layers[0].set.mask,
        Mask::Image {
            invert: true,
            metal: false
        }
    );
    assert_eq!((at(&h, 2), at(&h, 13)), (0.2, 0.9));
    // A mask that cannot be read leaves the layer's mask as it was and says so.
    let broken = d.join("broken.png");
    std::fs::write(&broken, b"not a png").unwrap();
    fill(&mut h, Place::Mask(uid), &broken);
    assert!(err(&h).starts_with("Could not read broken.png"));
    assert!(shown(&h, "mask.png"));
    assert_eq!((at(&h, 2), at(&h, 13)), (0.2, 0.9));
}

#[test]
fn the_bottom_layer_has_no_remove_or_move_buttons() {
    let (mut h, _d) = two_materials("bottom");
    red_layer(&mut h);
    h.get_by_role_and_label(Role::Button, "Remove layer 1");
    assert!(h
        .query_by_role_and_label(Role::Button, "Remove layer 2")
        .is_none());
    assert!(h
        .query_by_role_and_label(Role::Button, "Move layer 2 up")
        .is_none());
    assert!(h.query_by_label("Drag layer 2").is_none());
    assert!(off(&h, Role::Button, "Move layer 1 down") && off(&h, Role::Button, "Move layer 1 up"));
    let before = uids(&h);
    h.state_mut().remove_layer(before[1]);
    assert_eq!(uids(&h), before);
    // One at a time: two of these would undo each other.
    for (from, to) in [(0, 1), (1, 0), (0, 7), (7, 0)] {
        h.state_mut().move_layer(from, to);
        assert_eq!(uids(&h), before, "{from} to {to}");
    }
}

/// Presses on the drag source of layer `n`, moves to `to` in four steps and lets go there.
fn drag(h: &mut H, n: usize, to: egui::Pos2) {
    let from = h.get_by_label(&format!("Drag layer {n}")).rect().center();
    h.drag_at(from);
    h.run_steps(1);
    for t in 1..=4 {
        h.hover_at(from + (to - from) * (t as f32 / 4.0));
        h.run_steps(1);
    }
    h.drop_at(to);
    h.run_steps(2);
}

#[test]
fn layers_above_the_bottom_reorder() {
    let (mut h, _d) = two_materials("reorder");
    // Tall enough to show all three blocks: a release is a drop only on the part of the list in view.
    h.set_size(egui::vec2(1280.0, 2400.0));
    let a = red_layer(&mut h);
    let b = h.state_mut().add_colour_layer();
    settle(&mut h);
    let bottom = uids(&h)[2];
    assert_eq!(uids(&h), [b, a, bottom]);
    let sent = h.state().jobs_sent;
    h.state_mut().move_layer(0, 1);
    settle(&mut h);
    assert_eq!(uids(&h), [a, b, bottom]);
    assert_eq!(h.state().jobs_sent, sent + 1, "the new order is mixed");
    // The arrows do the same.
    press(&mut h, "Move layer 1 down");
    assert_eq!(uids(&h), [b, a, bottom]);
    press(&mut h, "Move layer 2 up");
    assert_eq!(uids(&h), [a, b, bottom]);
    // A drag onto the first layer's header puts the second layer first.
    let top = h.get_by_label("Drag layer 1").rect().center();
    drag(&mut h, 2, top);
    assert_eq!(uids(&h), [b, a, bottom]);
    // Nothing goes below the bottom layer: a release under it is no drop.
    let below = h
        .get_by_role_and_label(Role::Button, "Add layer")
        .rect()
        .center();
    assert!(below.y < 2400.0, "the whole list is in view");
    drag(&mut h, 1, below);
    assert_eq!(uids(&h), [b, a, bottom]);
    let on_bottom = h
        .get_by_role_and_label(Role::Slider, "Layer 3 base")
        .rect()
        .center();
    drag(&mut h, 1, on_bottom);
    assert_eq!(uids(&h), [b, a, bottom]);
    // The lowest place there is: just above the bottom layer.
    let last = h
        .get_by_role_and_label(Role::Slider, "Layer 2 crevices")
        .rect()
        .center();
    drag(&mut h, 1, last);
    assert_eq!(uids(&h), [a, b, bottom]);
}

#[test]
fn removing_a_layer_remakes_the_map() {
    let (mut h, _d) = two_materials("remove");
    red_layer(&mut h);
    assert_eq!(at(&h, 2), 0.9);
    press(&mut h, "Remove layer 1");
    settle(&mut h);
    assert_eq!(h.state().layers.len(), 1);
    assert_eq!((at(&h, 2), at(&h, 13)), (0.2, 0.2));
    assert_eq!(out(&h).masks.len(), 1);
}

#[test]
fn a_mask_for_a_removed_layer_is_dropped() {
    let (mut h, d) = two_materials("dropped");
    let mask = left(&d, "mask.png");
    let ctx = h.ctx.clone();
    let uid = h.state_mut().add_image_layer();
    h.state_mut().fill(Place::Mask(uid), mask.clone(), &ctx);
    h.state_mut().remove_layer(uid);
    assert!(!h.state().busy(), "the file being read went with its layer");
    settle(&mut h);
    assert_eq!(h.state().layers.len(), 1);
    assert!(h.state().status.is_none(), "{:?}", h.state().status);
    assert!(!h.state().open_files().contains(&mask));
    assert_eq!((at(&h, 2), at(&h, 13)), (0.2, 0.2));
}

#[test]
fn save_records_every_layer_and_takes_a_free_name() {
    let (mut h, d) = two_materials("save-layers");
    // The mask is named as the output would be, so the output takes the next free name.
    let mask = left(&d, "rock_roughness.png");
    let before = std::fs::read(&mask).unwrap();
    image_layer(&mut h, &mask);
    red_layer(&mut h);
    press(&mut h, "Save");
    assert_eq!(
        std::fs::read(&mask).unwrap(),
        before,
        "the mask file is not written over"
    );
    let m = marker::read(&std::fs::read(d.join("rock_roughness1.png")).expect("the numbered file"))
        .expect("a marker");
    let layers = m.settings["layers"].as_array().expect("a layer list");
    let kinds: Vec<&str> = layers
        .iter()
        .map(|l| l["mask"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["colour", "image", "whole"]);
    assert_eq!(
        PathBuf::from(layers[1]["mask"]["file"]["path"].as_str().unwrap()),
        mask
    );
    assert_eq!(
        layers[1]["mask"]["file"]["sha256"].as_str().unwrap().len(),
        64
    );
    assert_eq!(
        (&layers[0]["base"], &layers[2]["base"]),
        (&serde_json::json!(0.9), &serde_json::json!(0.2))
    );
    assert_eq!(layers[0]["mask"]["softness"], 0.0);
}

#[test]
fn the_metal_tick_reaches_the_preview() {
    let (mut h, d) = two_materials("metal");
    image_layer(&mut h, &left(&d, "mask.png"));
    let green = |h: &H, x: usize| {
        out(h).preview.as_ref().expect("packed maps")["r"][148 + 4 * (8 * 16 + x) + 1]
    };
    assert_eq!((green(&h, 2), green(&h, 13)), (0, 0));
    h.get_by_role_and_label(Role::CheckBox, "Show layer 1 as metal in the preview")
        .click_accesskit();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!((green(&h, 2), green(&h, 13)), (255, 0));
    // The roughness itself is the same with the tick.
    assert_eq!((at(&h, 2), at(&h, 13)), (0.9, 0.2));
}

fn both(ui: &mut egui::Ui, tab: &mut RoughTab) {
    column(ui, tab);
    egui::CentralPanel::default().show(ui, |ui| tab.draw_centre(ui));
}

/// The column with the 2D view beside it.
fn rig_centre() -> H {
    let (jobs, replies) = worker::spawn(|| {});
    Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .build_ui_state(both, RoughTab::new(jobs, replies))
}

/// `halves` open beside the 2D view, with one colour layer on top.
fn with_colour_layer(name: &str) -> (H, u64) {
    let d = temp(name);
    let mut h = rig_centre();
    open(&mut h, &halves(&d));
    let uid = h.state_mut().add_colour_layer();
    settle(&mut h);
    (h, uid)
}

fn click_at(h: &mut H, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run_steps(1);
    h.drag_at(pos);
    h.run_steps(1);
    h.drop_at(pos);
    h.run_steps(2);
}

/// The images the 2D view shows under `name`.
fn images(h: &H, name: &str) -> Vec<egui::Rect> {
    h.query_all_by_label(name)
        .filter(|n| n.accesskit_node().role() == Role::Image)
        .map(|n| n.rect())
        .collect()
}

fn colour(h: &H, i: usize) -> [f32; 3] {
    match h.state().layers[i].set.mask {
        Mask::Colour { rgb, .. } => rgb,
        ref other => panic!("no colour layer: {other:?}"),
    }
}

#[test]
fn a_pick_on_the_red_half_masks_that_half() {
    let (mut h, uid) = with_colour_layer("pick");
    assert!(!h.state_mut().take_flat());
    assert_eq!(images(&h, "Roughness").len(), 1);
    press(&mut h, "Pick colour for layer 1 from the 2D view");
    assert!(h.state_mut().take_flat());
    assert!(!h.state_mut().take_flat(), "asked once");
    assert_eq!(h.state().picking, Some(uid));
    assert!(shown(
        &h,
        "Click the albedo to pick the colour for layer 1."
    ));
    // The albedo is shown for the pick, whatever the Map box says.
    assert_eq!(h.state().show, Show::Roughness);
    let r = images(&h, "Albedo")[0];
    click_at(
        &mut h,
        egui::pos2(r.left() + r.width() * 0.25, r.center().y),
    );
    let rgb = colour(&h, 0);
    assert!(
        rgb.iter()
            .zip([0.8, 0.2, 0.2])
            .all(|(a, b)| (a - b).abs() < 0.01),
        "{rgb:?}"
    );
    assert_eq!(h.state().picking, None);
    assert_eq!(h.state().show, Show::Mask(uid));
    settle(&mut h);
    let o = out(&h);
    let mask = o
        .masks
        .iter()
        .find(|(u, _)| *u == uid)
        .and_then(|(_, m)| m.clone())
        .expect("the layer's mask");
    assert!(
        mask[8 * 16 + 2] > 0.99 && mask[8 * 16 + 13] < 0.01,
        "{} {}",
        mask[8 * 16 + 2],
        mask[8 * 16 + 13]
    );
    assert_eq!(images(&h, "Mask of layer 1").len(), 1);
    assert!(!shown(
        &h,
        "Click the albedo to pick the colour for layer 1."
    ));
    // In a 2 x 2 repeat a click reads its copy's own place: three quarters across the lower left copy is blue, though
    // it is in the left half of the four.
    press(&mut h, "Pick colour for layer 1 from the 2D view");
    h.get_by_role_and_label(Role::CheckBox, "Repeat 2x2")
        .click_accesskit();
    h.run_steps(2);
    let copies = images(&h, "Albedo");
    assert_eq!(copies.len(), 4);
    let copy = copies[2];
    assert!(
        copy.left() < copies[3].left() && copy.top() > copies[0].top(),
        "the lower left copy"
    );
    click_at(
        &mut h,
        egui::pos2(copy.left() + copy.width() * 0.75, copy.center().y),
    );
    let rgb = colour(&h, 0);
    assert!(
        rgb.iter()
            .zip([0.2, 0.2, 0.8])
            .all(|(a, b)| (a - b).abs() < 0.01),
        "{rgb:?}"
    );
}

#[test]
fn cancel_ends_a_pick_and_keeps_the_colour() {
    let (mut h, _uid) = with_colour_layer("cancel");
    press(&mut h, "Pick colour for layer 1 from the 2D view");
    assert_eq!(images(&h, "Albedo").len(), 1);
    press(&mut h, "Cancel");
    assert_eq!(h.state().picking, None);
    assert_eq!(colour(&h, 0), [0.5; 3]);
    assert!(!shown(
        &h,
        "Click the albedo to pick the colour for layer 1."
    ));
    assert_eq!(images(&h, "Roughness").len(), 1);
    // A click on the map with no pick running sets nothing.
    let r = images(&h, "Roughness")[0];
    click_at(&mut h, r.center());
    assert_eq!(colour(&h, 0), [0.5; 3]);
    // A pick whose layer is removed is over.
    press(&mut h, "Pick colour for layer 1 from the 2D view");
    press(&mut h, "Remove layer 1");
    assert_eq!(h.state().picking, None);
    assert!(!shown(
        &h,
        "Click the albedo to pick the colour for layer 1."
    ));
}

#[test]
fn the_2d_view_lists_roughness_albedo_and_each_mask() {
    let (mut h, uid) = with_colour_layer("list");
    h.get_by_role_and_label(Role::ComboBox, "Map").click();
    h.run_steps(2);
    let choices = |h: &H| -> Vec<String> {
        let all = h
            .query_all_by_role(Role::Button)
            .filter_map(|n| n.accesskit_node().label());
        all.filter(|l| {
            ["Roughness", "Albedo"].contains(&l.as_str()) || l.starts_with("Mask of layer")
        })
        .collect()
    };
    // The bottom layer covers everything, so it has no mask to show.
    assert_eq!(choices(&h), ["Roughness", "Albedo", "Mask of layer 1"]);
    h.get_by_role_and_label(Role::Button, "Albedo").click();
    h.run_steps(2);
    assert_eq!(h.state().show, Show::Albedo);
    assert_eq!(images(&h, "Albedo").len(), 1);
    press(&mut h, "Show mask of layer 1");
    assert_eq!(h.state().show, Show::Mask(uid));
    assert!(h.state_mut().take_flat());
    assert_eq!(images(&h, "Mask of layer 1").len(), 1);
    // The mask follows its layer when another goes on top.
    h.state_mut().add_image_layer();
    settle(&mut h);
    assert_eq!(images(&h, "Mask of layer 2").len(), 1);
    press(&mut h, "Remove layer 2");
    settle(&mut h);
    assert_eq!(h.state().show, Show::Roughness);
    assert_eq!(images(&h, "Roughness").len(), 1);
}

#[test]
fn a_slider_move_does_not_make_the_albedo_texture_again() {
    let (mut h, _uid) = with_colour_layer("texture");
    h.state_mut().show = Show::Albedo;
    h.run_steps(2);
    let albedo = |h: &H| -> Vec<egui::TextureId> {
        let m = h.ctx.tex_manager();
        let m = m.read();
        m.allocated()
            .filter(|(_, meta)| meta.name == "rough-albedo")
            .map(|(id, _)| *id)
            .collect()
    };
    let before = albedo(&h);
    assert_eq!(before.len(), 1);
    let sent = h.state().jobs_sent;
    h.state_mut().layers[1].set.base = 0.3;
    settle(&mut h);
    assert!(h.state().jobs_sent > sent);
    assert_eq!(albedo(&h), before);
    // Another albedo gets its own.
    let d = temp("texture-2");
    open(&mut h, &gradient(&d, "wood.png"));
    let after = albedo(&h);
    assert_eq!(after.len(), 1);
    assert_ne!(after, before);
}

#[test]
fn a_recipe_change_keeps_the_work_on_the_files_and_new_files_stop_it() {
    use std::sync::atomic::Ordering::Relaxed;
    let d = temp("stop");
    let (mut h, fake) = rig_fake();
    open_fake(&mut h, &gradient(&d, "rock.png"));
    let first = sent(&fake).pop().expect("the first job");
    // Base moves while the first job still reads the files (seconds at 4096): its map is called off, the reading
    // is not, or every touch in those seconds would start it again.
    h.state_mut().layers[0].set.base = 0.3;
    h.run_steps(2);
    let second = sent(&fake).pop().expect("a job for the new Base");
    assert!(first.cancel.load(Relaxed) && !first.stop.load(Relaxed));
    assert!(
        Arc::ptr_eq(&first.stop, &second.stop),
        "one flag for one reading of the files"
    );
    // A layer is recipe too.
    h.state_mut().add_colour_layer();
    h.run_steps(2);
    let third = sent(&fake).pop().expect("a job for the new layer");
    assert!(
        second.cancel.load(Relaxed)
            && !second.stop.load(Relaxed)
            && Arc::ptr_eq(&second.stop, &third.stop)
    );
    // Tiling changes what is read from the files: work on the old reading stops.
    h.state_mut().edges = Edges::DoesNotRepeat;
    h.run_steps(2);
    let fourth = sent(&fake).pop().expect("a job for the new tiling");
    assert!(third.stop.load(Relaxed) && !fourth.stop.load(Relaxed));
    // So does a normal.
    let (ctx, n) = (h.ctx.clone(), normal(&d, "other_n.png"));
    h.state_mut().fill(Place::Normal, n, &ctx);
    until(&mut h, "the normal is read", |t| !t.busy());
    h.run_steps(2);
    let fifth = sent(&fake).pop().expect("a job with the normal");
    assert!(fifth.normal.is_some() && fourth.stop.load(Relaxed) && !fifth.stop.load(Relaxed));
    // And another albedo.
    let e = temp("stop-2");
    open_fake(&mut h, &gradient(&e, "wood.png"));
    let sixth = sent(&fake).pop().expect("the new albedo's job");
    assert!(fifth.stop.load(Relaxed) && fifth.cancel.load(Relaxed) && !sixth.stop.load(Relaxed));
}

#[test]
fn a_colour_held_in_the_picker_shows_drafts() {
    let d = temp("held-colour");
    let (mut h, fake) = rig_fake();
    open_fake(&mut h, &halves(&d));
    h.state_mut().add_colour_layer();
    h.run_steps(2);
    fake.replies
        .send(fake_output(h.state().jobs_sent, false))
        .unwrap();
    h.run_steps(2);
    sent(&fake);
    // The picker's R box: a press on it and a move to the right raises the red.
    h.get_by_label("Colour of layer 1").click();
    h.run_steps(2);
    let c = h
        .query_all_by_role(Role::SpinButton)
        .next()
        .expect("the picker's boxes")
        .rect()
        .center();
    h.hover_at(c);
    h.step();
    h.drag_at(c);
    h.step();
    h.hover_at(c + egui::vec2(30.0, 0.0));
    // Held still for a second: longer than the update delay, so jobs go out while the button is down.
    h.run_steps(4);
    assert_ne!(colour(&h, 0), [0.5; 3], "the drag changed the colour");
    let during = sent(&fake);
    let drafts: Vec<bool> = during.iter().map(|j| j.draft).collect();
    assert!(
        !drafts.is_empty() && drafts.iter().all(|d| *d),
        "only drafts while the colour is held: {drafts:?}"
    );
    h.drop_at(c + egui::vec2(30.0, 0.0));
    h.run_steps(2);
    let last = sent(&fake).pop().expect("a job on release");
    assert!(!last.draft, "the full map follows");
}

#[test]
fn a_stale_error_clears_on_valid_albedo_and_no_range_hides_while_normal_prepares() {
    let d = temp("polish");
    let (mut h, fake) = rig_fake();
    let alb = halves(&d);
    h.state_mut().status = Some(Err("old error".into()));
    open_fake(&mut h, &alb);
    assert!(
        h.state().status.is_none(),
        "stale Err should clear when a valid albedo arrives"
    );

    // Add a normal before the worker has reported on it: shape signals must not say "no range".
    let n = d.join("wall_n.png");
    image::RgbaImage::from_fn(16, 16, |_, _| image::Rgba([128, 128, 255, 255]))
        .save(&n)
        .unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().fill(Place::Normal, n, &ctx);
    until(&mut h, "the normal is read", |t| !t.busy());
    let mut o = fake_output(h.state().jobs_sent, false);
    if let Reply::Done(ref mut out) = o {
        out.flat = [false, false, true, true, true];
        out.prepared = Arc::new(Prepared {
            size: (16, 16),
            wrap: true,
            signals: Default::default(),
            lab: Default::default(),
            has_normal: false,
            report: None,
        });
    }
    fake.replies.send(o).unwrap();
    h.run_steps(2);
    assert!(
        h.query_by_label("This texture has no range in Height, Edges, Crevices.")
            .is_none(),
        "stale shape no-range message must be suppressed while normal is preparing"
    );
}

#[test]
fn a_normal_for_the_old_albedo_does_not_land_on_a_new_one() {
    let d = temp("normal-race");
    let (mut h, _fake) = rig_fake();
    let a1 = halves(&d);
    let d2 = temp("normal-race-2");
    let a2 = gradient(&d2, "wood.png");
    let old_n = d.join("old_n.png");
    image::RgbaImage::from_fn(16, 16, |_, _| image::Rgba([128, 128, 255, 255]))
        .save(&old_n)
        .unwrap();

    // Open first albedo, start loading a normal for it, then open second albedo while first normal is in flight.
    open_fake(&mut h, &a1);
    let ctx = h.ctx.clone();
    h.state_mut().fill(Place::Normal, old_n, &ctx);
    h.state_mut().open_albedo(a2.clone(), &ctx);
    until(&mut h, "second albedo opens", |t| {
        t.albedo.as_ref().is_some_and(|(s, _)| s.path == a2)
    });
    h.run_steps(2);
    assert!(
        h.state().normal.is_none(),
        "old albedo's normal must not attach to the new albedo"
    );
}
