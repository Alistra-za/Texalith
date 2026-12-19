//! The Roughness thread: the tab sends a `Job`, the thread keeps only the newest one queued and answers with its
//! output. It keeps the prepared signals and each layer's mask between jobs, so a slider move mixes and nothing
//! more. Drafts below the full size have a set of their own.
use super::mix::{layer_mask, mix_masks};
use super::signals::{prepare, Prepared};
use super::{out_size, Layer, Mask, Settings};
use crate::from_normal::maps::Gray;
use crate::from_normal::master::{Edges, Green};
use crate::from_normal::MAX_SIZE;
use crate::preview_maps::{albedo_dds, normal_dds, rough_dds, Maps};
use crate::resample::resample;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use texcore::image::Rgba32F;

/// The longest side a draft is made at, while a slider is held.
pub const DRAFT_SIZE: u32 = 1024;

pub struct JobLayer {
    /// The tab's id for the layer; the mask cache is keyed by it.
    pub uid: u64,
    pub set: Layer,
    /// The mask image of a `Mask::Image` layer, as `rnm::blend::red` reads it.
    pub plane: Option<Arc<Gray>>,
}

pub struct Job {
    pub id: u64,
    pub albedo: Arc<Rgba32F>,
    pub normal: Option<Arc<Rgba32F>>,
    pub edges: Edges,
    pub green: Option<Green>,
    /// Top first; the last is the whole-texture bottom layer.
    pub layers: Vec<JobLayer>,
    pub soften: f32,
    pub lowest: f32,
    pub highest: f32,
    pub draft: bool,
    /// Set by the tab when a newer job replaces this one: this job's map is not wanted. What it reads from the files
    /// still is, so a job that is cancelled only makes and keeps its set and sends nothing.
    pub cancel: Arc<AtomicBool>,
    /// Set by the tab when the files or how they are read changed (another albedo or normal, Tiling, the normal's
    /// green): nothing this job would make is of use. Every job made from one reading shares the flag.
    pub stop: Arc<AtomicBool>,
}

impl Job {
    /// The recipe this job mixes: its layers' settings and the three whole-map values.
    pub fn settings(&self) -> Settings {
        Settings {
            layers: self.layers.iter().map(|l| l.set.clone()).collect(),
            soften: self.soften,
            lowest: self.lowest,
            highest: self.highest,
        }
    }
}

pub struct Output {
    pub id: u64,
    pub draft: bool,
    /// What the map was mixed from. Save reads its size, edges and green from here.
    pub prepared: Arc<Prepared>,
    /// The recipe that was mixed. Save records this, not the column's state.
    pub settings: Settings,
    /// A signal with no range in this texture, in signal order: its amount does nothing.
    pub flat: [bool; 5],
    pub rough: Gray,
    pub mean: f32,
    pub p05: f32,
    pub p95: f32,
    /// Each layer's uid and mask, in layer order; `None` for a whole-texture layer.
    pub masks: Vec<(u64, Option<Arc<Vec<f32>>>)>,
    /// The 3D preview's maps, packed on this thread; `None` from `compute` alone.
    pub preview: Option<Arc<Maps>>,
}

pub enum Reply {
    Done(Box<Output>),
    Failed { id: u64, message: String },
}

fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// What a mask is made from. The metal tick is the preview's and changes no mask.
fn mask_key(m: &Mask) -> Mask {
    match m {
        Mask::Image { invert, .. } => Mask::Image {
            invert: *invert,
            metal: false,
        },
        m => m.clone(),
    }
}

struct KeptMask {
    uid: u64,
    key: Mask,
    plane: Option<Arc<Gray>>,
    data: Arc<Vec<f32>>,
}

/// Packed `a` and optional `n` DDS buffers shared with the preview thread.
type PackedBase = (Arc<Vec<u8>>, Option<Arc<Vec<u8>>>);

/// One `Prepared` and what was made on it.
struct Kept {
    albedo: Arc<Rgba32F>,
    normal: Option<Arc<Rgba32F>>,
    edges: Edges,
    green: Option<Green>,
    prepared: Arc<Prepared>,
    flat: [bool; 5],
    masks: Vec<KeptMask>,
    /// The preview's `a` and `n` maps, packed by the first `finish` on this set.
    packed: Option<PackedBase>,
}

impl Kept {
    fn is_for(&self, job: &Job) -> bool {
        let same_green = self.green == job.green
            || matches!(
                (self.green, job.green, self.prepared.report.as_ref()),
                (None, Some(g), Some(r)) if r.green == g
            );
        Arc::ptr_eq(&self.albedo, &job.albedo)
            && same(&self.normal, &job.normal)
            && self.edges == job.edges
            && same_green
    }
}

/// What the thread keeps between jobs: one set at the full size, and one for drafts made below it.
#[derive(Default)]
pub struct Cache {
    pub prepares: u32,
    pub mask_builds: u32,
    full: Option<Kept>,
    draft: Option<Kept>,
}

/// `Ok(None)` when the job was cancelled or stopped.
pub fn compute(cache: &mut Cache, job: &Job) -> Result<Option<Output>, String> {
    Ok(run(cache, job)?.map(|(o, _)| o))
}

/// The job's output, and whether it was made on the draft set.
fn run(cache: &mut Cache, job: &Job) -> Result<Option<(Output, bool)>, String> {
    let (cancel, stop) = (&*job.cancel, &*job.stop);
    let cancelled = || cancel.load(Ordering::Relaxed);
    let stopped = || stop.load(Ordering::Relaxed);
    if stopped() {
        return Ok(None);
    }
    let source = (job.albedo.width, job.albedo.height);
    let full = out_size(source, MAX_SIZE);
    let size = if job.draft {
        out_size(source, DRAFT_SIZE)
    } else {
        full
    };
    // A draft of a texture that is small already is the full map, so it uses the full set.
    let small = size != full;
    // A set of another albedo is of no use now, and a full one is half a gigabyte at 4096.
    for slot in [&mut cache.full, &mut cache.draft] {
        if slot
            .as_ref()
            .is_some_and(|k| !Arc::ptr_eq(&k.albedo, &job.albedo) || !same(&k.normal, &job.normal))
        {
            *slot = None;
        }
    }
    let slot = if small {
        &mut cache.draft
    } else {
        &mut cache.full
    };
    if !slot.as_ref().is_some_and(|k| k.is_for(job)) {
        // The old set goes first, so two are never held at once.
        *slot = None;
        // Seconds at 4096, and no setting of the recipe changes it: a job that is only cancelled finishes it, so a
        // slider touched while the files are read does not start the reading again.
        let prepared = match prepare(
            &job.albedo,
            job.normal.as_deref(),
            size,
            job.edges,
            job.green,
            stop,
        ) {
            Ok(p) => p,
            Err(_) if stopped() => return Ok(None),
            Err(e) => return Err(e),
        };
        cache.prepares += 1;
        let flat = [0, 1, 2, 3, 4].map(|k| prepared.signals[k].iter().all(|&v| v == 0.0));
        *slot = Some(Kept {
            albedo: job.albedo.clone(),
            normal: job.normal.clone(),
            edges: job.edges,
            green: job.green,
            prepared: Arc::new(prepared),
            flat,
            masks: vec![],
            packed: None,
        });
    }
    let kept = slot.as_mut().expect("made above");
    let prepared = match (kept.green, job.green, kept.prepared.report.as_ref()) {
        (None, Some(g), Some(r)) if r.green == g && r.green_guessed => {
            let mut p = (*kept.prepared).clone();
            if let Some(rep) = &mut p.report {
                rep.green_guessed = false;
                rep.green_sure = true;
            }
            Arc::new(p)
        }
        _ => kept.prepared.clone(),
    };
    let mut masks = Vec::with_capacity(job.layers.len());
    let mut next = Vec::new();
    for l in &job.layers {
        if cancelled() {
            return Ok(None);
        }
        let key = mask_key(&l.set.mask);
        if key == Mask::Whole {
            masks.push((l.uid, None));
            continue;
        }
        let old = kept
            .masks
            .iter()
            .find(|m| m.uid == l.uid && m.key == key && same(&m.plane, &l.plane));
        let data = match old {
            Some(m) => m.data.clone(),
            None => {
                cache.mask_builds += 1;
                Arc::new(
                    layer_mask(&prepared, &key, l.plane.as_deref())
                        .expect("not a whole-texture layer"),
                )
            }
        };
        next.push(KeptMask {
            uid: l.uid,
            key,
            plane: l.plane.clone(),
            data: data.clone(),
        });
        masks.push((l.uid, Some(data)));
    }
    // Masks of layers that are gone are dropped here.
    kept.masks = next;
    let settings = job.settings();
    let refs: Vec<Option<&[f32]>> = masks
        .iter()
        .map(|(_, m)| m.as_ref().map(|m| m.as_slice()))
        .collect();
    let Some(o) = mix_masks(&prepared, &refs, &settings, cancel) else {
        return Ok(None);
    };
    let out = Output {
        id: job.id,
        draft: job.draft,
        prepared,
        settings,
        flat: kept.flat,
        rough: o.rough,
        mean: o.mean,
        p05: o.p05,
        p95: o.p95,
        masks,
        preview: None,
    };
    Ok(Some((out, small)))
}

/// `compute`, then the preview's maps packed: `a` and `n` once per prepared set, `r` for every job. A draft reuses the
/// full set's packed `a` and `n` when available, so the ball's albedo and normal stay sharp while dragging.
pub fn finish(cache: &mut Cache, job: &Job) -> Result<Option<Output>, String> {
    let Some((mut o, small)) = run(cache, job)? else {
        return Ok(None);
    };
    let size = o.prepared.size;
    let full_packed = small
        .then_some(cache.full.as_ref())
        .flatten()
        .filter(|k| k.is_for(job))
        .and_then(|k| k.packed.as_ref())
        .map(|(a, n)| (Arc::clone(a), n.clone()));
    let (a, n) = match full_packed {
        Some(pair) => pair,
        None => {
            let kept = if small {
                &mut cache.draft
            } else {
                &mut cache.full
            }
            .as_mut()
            .expect("run kept it");
            let pair = kept.packed.get_or_insert_with(|| {
                // The preview's light reads a DirectX normal.
                let flip = o
                    .prepared
                    .report
                    .as_ref()
                    .is_some_and(|r| r.green == Green::Opengl);
                let n = job
                    .normal
                    .as_ref()
                    .map(|n| Arc::new(normal_dds(size, &resample(n, size).px, flip)));
                (
                    Arc::new(albedo_dds(size, &resample(&job.albedo, size).px)),
                    n,
                )
            });
            (Arc::clone(&pair.0), pair.1.clone())
        }
    };
    let ticked: Vec<&[f32]> = job
        .layers
        .iter()
        .zip(&o.masks)
        .filter(|(l, _)| matches!(l.set.mask, Mask::Image { metal: true, .. }))
        .filter_map(|(_, (_, m))| m.as_ref().map(|m| m.as_slice()))
        .collect();
    let metal: Option<Vec<f32>> = (!ticked.is_empty()).then(|| {
        (0..o.rough.px.len())
            .map(|i| ticked.iter().map(|m| m[i]).fold(0.0, f32::max))
            .collect()
    });
    let mut maps = Maps::from([
        ("a", a),
        ("r", Arc::new(rough_dds(&o.rough, metal.as_deref()))),
    ]);
    if let Some(n) = n {
        maps.insert("n", n);
    }
    o.preview = Some(Arc::new(maps));
    Ok(Some(o))
}

/// The thread: before each job it drops every older queued job; a cancelled job sends nothing. `repaint` runs after
/// each reply.
pub fn spawn(repaint: impl Fn() + Send + 'static) -> (Sender<Job>, Receiver<Reply>) {
    let (job_tx, job_rx) = channel::<Job>();
    let (reply_tx, reply_rx) = channel();
    std::thread::Builder::new()
        .name("rough".into())
        .spawn(move || {
            let mut cache = Cache::default();
            while let Ok(first) = job_rx.recv() {
                let job = job_rx.try_iter().last().unwrap_or(first);
                let reply = match finish(&mut cache, &job) {
                    Ok(Some(o)) => {
                        if job.cancel.load(Ordering::Relaxed) {
                            continue;
                        }
                        Reply::Done(Box::new(o))
                    }
                    Ok(None) => continue,
                    Err(message) => Reply::Failed {
                        id: job.id,
                        message,
                    },
                };
                if reply_tx.send(reply).is_err() {
                    break;
                }
                repaint();
            }
        })
        .expect("spawn the rough thread");
    (job_tx, reply_rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rough::mix::mix;
    use crate::rough::testkit::{flat, no, pair, three_layers};
    use crate::rough::Amounts;
    use std::time::Duration;

    fn arcs((a, n): (Rgba32F, Rgba32F)) -> (Arc<Rgba32F>, Arc<Rgba32F>) {
        (Arc::new(a), Arc::new(n))
    }

    /// A full-size job with id 1, Repeats, a guessed green, Soften 0 and limits 0 and 1.
    fn job(albedo: &Arc<Rgba32F>, normal: Option<&Arc<Rgba32F>>, layers: Vec<JobLayer>) -> Job {
        Job {
            id: 1,
            albedo: albedo.clone(),
            normal: normal.cloned(),
            edges: Edges::Repeats,
            green: None,
            layers,
            soften: 0.0,
            lowest: 0.0,
            highest: 1.0,
            draft: false,
            cancel: Arc::new(no()),
            stop: Arc::new(no()),
        }
    }

    fn bottom(base: f32) -> JobLayer {
        JobLayer {
            uid: 1,
            set: Layer {
                mask: Mask::Whole,
                base,
                amounts: Amounts::default(),
            },
            plane: None,
        }
    }

    fn colour(base: f32, tolerance: f32) -> JobLayer {
        let mask = Mask::Colour {
            rgb: [0.5; 3],
            tolerance,
            softness: 10.0,
        };
        JobLayer {
            uid: 2,
            set: Layer {
                mask,
                base,
                amounts: Amounts::default(),
            },
            plane: None,
        }
    }

    fn image(metal: bool, plane: &Arc<Gray>) -> JobLayer {
        let mask = Mask::Image {
            invert: false,
            metal,
        };
        JobLayer {
            uid: 2,
            set: Layer {
                mask,
                base: 0.9,
                amounts: Amounts::default(),
            },
            plane: Some(plane.clone()),
        }
    }

    fn ones(side: u32) -> Arc<Gray> {
        Arc::new(Gray {
            width: side,
            height: side,
            px: vec![1.0; (side * side) as usize],
        })
    }

    fn texel(dds: &[u8], i: usize) -> [u8; 4] {
        dds[148 + 4 * i..152 + 4 * i].try_into().unwrap()
    }

    #[test]
    fn a_new_source_gives_a_flat_map_at_its_base() {
        let (a, n) = arcs(pair(64, 64));
        let o = compute(&mut Cache::default(), &job(&a, Some(&n), vec![bottom(0.6)]))
            .unwrap()
            .unwrap();
        assert_eq!(
            ((o.rough.width, o.rough.height), o.draft),
            ((64, 64), false)
        );
        assert!(o.rough.px.iter().all(|&v| v == 0.6));
        assert_eq!((o.mean, o.p05, o.p95), (0.6, 0.6, 0.6));
        assert_eq!(o.masks.len(), 1);
        assert!(o.masks[0].1.is_none());
    }

    #[test]
    fn a_slider_move_prepares_nothing_and_remakes_no_mask() {
        let (a, n) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        // Base, then Base again, then Tolerance: only the last one makes the mask again.
        for (base, tolerance, builds) in [(0.3, 10.0, 1), (0.4, 10.0, 1), (0.4, 12.0, 2)] {
            compute(
                &mut cache,
                &job(&a, Some(&n), vec![colour(base, tolerance), bottom(0.6)]),
            )
            .unwrap()
            .unwrap();
            assert_eq!((cache.prepares, cache.mask_builds), (1, builds));
        }
    }

    #[test]
    fn an_image_mask_is_kept_until_its_file_or_invert_changes() {
        let (a, _) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        let plane = ones(64);
        let mut run = |layer: JobLayer| {
            compute(&mut cache, &job(&a, None, vec![layer, bottom(0.6)]))
                .unwrap()
                .unwrap();
            cache.mask_builds
        };
        // The metal tick is the preview's, so it makes no mask.
        assert_eq!(
            [run(image(false, &plane)), run(image(true, &plane))],
            [1, 1]
        );
        // Another file, even with the same texels, is another mask.
        assert_eq!(run(image(true, &ones(64))), 2);
        let inverted = JobLayer {
            set: Layer {
                mask: Mask::Image {
                    invert: true,
                    metal: true,
                },
                ..image(true, &plane).set
            },
            ..image(true, &plane)
        };
        assert_eq!(run(inverted), 3);
    }

    #[test]
    fn a_removed_layers_mask_is_dropped() {
        let (a, _) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        for (layers, builds) in [
            (vec![colour(0.3, 10.0), bottom(0.6)], 1),
            (vec![bottom(0.6)], 1),
            (vec![colour(0.3, 10.0), bottom(0.6)], 2),
        ] {
            compute(&mut cache, &job(&a, None, layers))
                .unwrap()
                .unwrap();
            assert_eq!(cache.mask_builds, builds);
        }
        assert_eq!(cache.full.as_ref().unwrap().masks.len(), 1);
    }

    #[test]
    fn the_full_output_is_what_mix_gives() {
        let (a, n, plane, s) = three_layers();
        let p = prepare(&a, Some(&n), (256, 256), Edges::Repeats, None, &no()).unwrap();
        let want = mix(&p, &[None, Some(&plane), None], &s);
        let plane = Arc::new(plane);
        let layers = s
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| JobLayer {
                uid: 10 + i as u64,
                set: l.clone(),
                plane: (i == 1).then(|| plane.clone()),
            })
            .collect();
        let (a, n) = arcs((a, n));
        let j = Job {
            soften: s.soften,
            lowest: s.lowest,
            highest: s.highest,
            ..job(&a, Some(&n), layers)
        };
        let o = compute(&mut Cache::default(), &j).unwrap().unwrap();
        assert_eq!(o.rough.px, want.rough.px);
        assert_eq!((o.mean, o.p05, o.p95), (want.mean, want.p05, want.p95));
        assert_eq!(o.settings, s);
        assert_eq!(
            o.masks
                .iter()
                .map(|(uid, m)| (*uid, m.is_some()))
                .collect::<Vec<_>>(),
            [(10, true), (11, true), (12, false)]
        );
    }

    #[test]
    fn a_draft_is_made_at_1024_and_a_small_source_is_prepared_once() {
        let wide = Arc::new(flat(2048, 8, [0.5, 0.5, 0.5]));
        let mut cache = Cache::default();
        let size = |cache: &mut Cache, a: &Arc<Rgba32F>, draft: bool| {
            let o = compute(
                cache,
                &Job {
                    draft,
                    ..job(a, None, vec![bottom(0.6)])
                },
            )
            .unwrap()
            .unwrap();
            assert_eq!(o.draft, draft);
            (o.rough.width, o.rough.height)
        };
        assert_eq!(
            [
                size(&mut cache, &wide, true),
                size(&mut cache, &wide, false)
            ],
            [(1024, 4), (2048, 8)]
        );
        assert_eq!(cache.prepares, 2);
        // Both sets are kept: a second draft and a second full job prepare nothing.
        assert_eq!(
            [
                size(&mut cache, &wide, true),
                size(&mut cache, &wide, false)
            ],
            [(1024, 4), (2048, 8)]
        );
        assert_eq!(cache.prepares, 2);
        let (small, _) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        assert_eq!(
            [
                size(&mut cache, &small, true),
                size(&mut cache, &small, false)
            ],
            [(64, 64), (64, 64)]
        );
        assert_eq!(cache.prepares, 1);
    }

    #[test]
    fn another_albedo_or_normal_or_setting_prepares_again() {
        let (a, n) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        let mut run = |j: Job| {
            compute(&mut cache, &j).unwrap().unwrap();
            cache.prepares
        };
        assert_eq!(
            [
                run(job(&a, Some(&n), vec![bottom(0.6)])),
                run(job(&a, Some(&n), vec![bottom(0.2)]))
            ],
            [1, 1]
        );
        assert_eq!(run(job(&a, None, vec![bottom(0.6)])), 2);
        assert_eq!(
            run(Job {
                edges: Edges::DoesNotRepeat,
                ..job(&a, None, vec![bottom(0.6)])
            }),
            3
        );
        assert_eq!(
            run(Job {
                green: Some(Green::Opengl),
                ..job(&a, Some(&n), vec![bottom(0.6)])
            }),
            4
        );
        // The same texels in another image are another source.
        assert_eq!(
            run(job(&Arc::new((*a).clone()), None, vec![bottom(0.6)])),
            5
        );
    }

    #[test]
    fn signals_without_a_range_are_named() {
        let (a, n) = arcs(pair(256, 256));
        let flat_of = |a: &Arc<Rgba32F>, n: Option<&Arc<Rgba32F>>| {
            compute(&mut Cache::default(), &job(a, n, vec![bottom(0.6)]))
                .unwrap()
                .unwrap()
                .flat
        };
        assert_eq!(flat_of(&a, Some(&n)), [false; 5]);
        assert_eq!(flat_of(&a, None), [false, false, true, true, true]);
        assert_eq!(
            flat_of(&Arc::new(flat(64, 64, [0.4, 0.3, 0.2])), None),
            [true; 5]
        );
    }

    #[test]
    fn a_cancelled_job_gives_nothing_but_keeps_what_it_read() {
        let (a, n) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        // The recipe moved on (a slider, a layer): this job's map is not wanted, the set it reads is.
        let j = job(&a, Some(&n), vec![bottom(0.6)]);
        j.cancel.store(true, Ordering::Relaxed);
        assert!(compute(&mut cache, &j).unwrap().is_none());
        assert_eq!(cache.prepares, 1);
        // The next job mixes on that set and prepares nothing.
        assert!(compute(&mut cache, &job(&a, Some(&n), vec![bottom(0.3)]))
            .unwrap()
            .is_some());
        assert_eq!(cache.prepares, 1);
    }

    #[test]
    fn a_stopped_job_reads_nothing() {
        let (a, n) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        // The files changed: nothing this job would make is of use.
        let j = job(&a, Some(&n), vec![bottom(0.6)]);
        j.cancel.store(true, Ordering::Relaxed);
        j.stop.store(true, Ordering::Relaxed);
        assert!(compute(&mut cache, &j).unwrap().is_none());
        assert_eq!(cache.prepares, 0);
        assert!(compute(&mut cache, &job(&a, Some(&n), vec![bottom(0.6)]))
            .unwrap()
            .is_some());
        assert_eq!(cache.prepares, 1);
    }

    #[test]
    fn the_preview_binds_albedo_normal_and_roughness() {
        let (a, n) = arcs(pair(64, 64));
        let maps = |j: Job| {
            finish(&mut Cache::default(), &j)
                .unwrap()
                .unwrap()
                .preview
                .expect("packed maps")
        };
        let keys = |m: &Maps| {
            let mut k: Vec<_> = m.keys().copied().collect();
            k.sort();
            k
        };
        let with = maps(job(&a, Some(&n), vec![bottom(0.6)]));
        assert_eq!(keys(&with), ["a", "n", "r"]);
        assert_eq!(texel(&with["r"], 0), [153, 0, 255, 255]);
        // The albedo is bound as sRGB, as it is stored.
        let u = |d: &[u8], at: usize| u32::from_le_bytes(d[at..at + 4].try_into().unwrap());
        assert_eq!(
            (u(&with["a"], 128), u(&with["a"], 16), u(&with["a"], 12)),
            (29, 64, 64)
        );
        assert_eq!(
            texel(&with["a"], 5)[0],
            (a.px[5][0].clamp(0.0, 1.0) * 255.0).round() as u8
        );
        assert_eq!(keys(&maps(job(&a, None, vec![bottom(0.6)]))), ["a", "r"]);
        // A ticked mask is the metal; with two, the larger wins at each texel.
        let half = Arc::new(Gray {
            width: 64,
            height: 64,
            px: (0..64 * 64)
                .map(|i| if i % 64 < 32 { 1.0 } else { 0.0 })
                .collect(),
        });
        let metal = maps(job(&a, None, vec![image(true, &half), bottom(0.6)]));
        assert_eq!(
            (texel(&metal["r"], 0)[1], texel(&metal["r"], 63)[1]),
            (255, 0)
        );
        let other = JobLayer {
            uid: 3,
            ..image(true, &ones(64))
        };
        let both = maps(job(&a, None, vec![other, image(true, &half), bottom(0.6)]));
        assert_eq!(
            (texel(&both["r"], 0)[1], texel(&both["r"], 63)[1]),
            (255, 255)
        );
        assert_eq!(
            texel(
                &maps(job(&a, None, vec![image(false, &half), bottom(0.6)]))["r"],
                0
            )[1],
            0
        );
        // A normal read as OpenGL is bound with its green flipped back.
        let gl = maps(Job {
            green: Some(Green::Opengl),
            ..job(&a, Some(&n), vec![bottom(0.6)])
        });
        let dx = maps(Job {
            green: Some(Green::Directx),
            ..job(&a, Some(&n), vec![bottom(0.6)])
        });
        let greens = |m: &Maps| {
            (0..64 * 64)
                .map(|i| i32::from(texel(&m["n"], i)[1]))
                .collect::<Vec<_>>()
        };
        assert!(
            greens(&dx).iter().any(|&g| (g - 128).abs() > 8),
            "the normal is flat"
        );
        assert!(greens(&gl)
            .iter()
            .zip(greens(&dx))
            .all(|(g, d)| (g + d - 255).abs() <= 1));
    }

    #[test]
    fn the_newest_job_wins() {
        // The first repaint blocks the thread until jobs 2 and 3 are both queued.
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let gate = std::sync::Mutex::new(gate_rx);
        let (tx, rx) = spawn(move || {
            let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(10));
        });
        let (a, n) = arcs(pair(64, 64));
        let numbered = |id| Job {
            id,
            ..job(&a, Some(&n), vec![bottom(0.6)])
        };
        let id = |r: Reply| match r {
            Reply::Done(o) => {
                assert!(
                    o.preview.is_some(),
                    "the thread packs the preview's maps, so the window's thread does not"
                );
                o.id
            }
            Reply::Failed { message, .. } => panic!("{message}"),
        };
        tx.send(numbered(1)).unwrap();
        assert_eq!(
            id(rx.recv_timeout(Duration::from_secs(10)).expect("output 1")),
            1
        );
        tx.send(numbered(2)).unwrap();
        tx.send(numbered(3)).unwrap();
        drop(gate_tx);
        assert_eq!(
            id(rx.recv_timeout(Duration::from_secs(10)).expect("output 3")),
            3
        );
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "job 2 never arrives"
        );
    }

    #[test]
    fn a_job_cancelled_in_the_queue_sends_nothing() {
        let (tx, rx) = spawn(|| {});
        let (a, n) = arcs(pair(64, 64));
        let j = job(&a, Some(&n), vec![bottom(0.6)]);
        j.cancel.store(true, Ordering::Relaxed);
        tx.send(j).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        tx.send(Job {
            id: 2,
            ..job(&a, Some(&n), vec![bottom(0.6)])
        })
        .unwrap();
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(10)), Ok(Reply::Done(o)) if o.id == 2)
        );
    }

    #[test]
    fn switching_green_from_guess_to_the_guessed_value_reuses_the_prepared_set() {
        let (a, n) = arcs(pair(64, 64));
        let mut cache = Cache::default();
        let o1 = compute(&mut cache, &job(&a, Some(&n), vec![bottom(0.6)]))
            .unwrap()
            .unwrap();
        assert_eq!(cache.prepares, 1);
        let guessed = o1.prepared.report.as_ref().expect("normal report").green;
        let o2 = compute(
            &mut cache,
            &Job {
                green: Some(guessed),
                ..job(&a, Some(&n), vec![bottom(0.6)])
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            cache.prepares, 1,
            "switching Guess -> guessed value must reuse prepared set"
        );
        assert!(Arc::ptr_eq(&o1.prepared.signals, &o2.prepared.signals));
        assert!(Arc::ptr_eq(&o1.prepared.lab, &o2.prepared.lab));
        assert!(!o2.prepared.report.as_ref().unwrap().green_guessed);
    }

    /// A Base change one second into the first job of a 4096 pair: the reading goes on, and the new job's map follows
    /// it. Before the two flags the reading started again from zero.
    fn slider_touched_while_the_files_are_read() {
        let (a, n) = arcs(pair(4096, 4096));
        let (tx, rx) = spawn(|| {});
        let layers = |base: f32| vec![colour(0.3, 10.0), bottom(base)];
        let first = job(&a, Some(&n), layers(0.6));
        let (cancel, stop) = (first.cancel.clone(), first.stop.clone());
        let t = std::time::Instant::now();
        tx.send(first).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        cancel.store(true, Ordering::Relaxed);
        tx.send(Job {
            id: 2,
            stop,
            ..job(&a, Some(&n), layers(0.3))
        })
        .unwrap();
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(120)), Ok(Reply::Done(o)) if o.id == 2)
        );
        println!(
            "Base changed 1 s into the first job: its map is here {:.3} s after the open",
            t.elapsed().as_secs_f64()
        );
    }

    /// Run with `--release --ignored --nocapture`: the times a person waits at 4096.
    #[test]
    #[ignore]
    fn timings_at_4096() {
        use std::time::Instant;
        slider_touched_while_the_files_are_read();
        let (a, n) = arcs(pair(4096, 4096));
        let mut cache = Cache::default();
        let layers = |base: f32| vec![colour(0.3, 10.0), bottom(base)];
        let time = |what: &str, cache: &mut Cache, j: Job, packed: bool| {
            let t = Instant::now();
            let o = if packed {
                finish(cache, &j)
            } else {
                compute(cache, &j)
            };
            o.unwrap().unwrap();
            println!("{what}: {:.3} s", t.elapsed().as_secs_f64());
        };
        time(
            "first full job (prepare, one mask, mix)",
            &mut cache,
            job(&a, Some(&n), layers(0.6)),
            false,
        );
        time(
            "full job, Base only, Soften 0",
            &mut cache,
            job(&a, Some(&n), layers(0.5)),
            false,
        );
        time(
            "full job, Base only, Soften 4",
            &mut cache,
            Job {
                soften: 4.0,
                ..job(&a, Some(&n), layers(0.4))
            },
            false,
        );
        time(
            "full job with a, n and r packed for the first time",
            &mut cache,
            job(&a, Some(&n), layers(0.3)),
            true,
        );
        time(
            "full job with r packed, a and n kept",
            &mut cache,
            job(&a, Some(&n), layers(0.2)),
            true,
        );
        time(
            "first draft job (prepare at 1024)",
            &mut cache,
            Job {
                draft: true,
                ..job(&a, Some(&n), layers(0.6))
            },
            true,
        );
        time(
            "draft job, Base only, set kept",
            &mut cache,
            Job {
                draft: true,
                ..job(&a, Some(&n), layers(0.5))
            },
            true,
        );
        time(
            "draft job, Tolerance, set kept",
            &mut cache,
            Job {
                draft: true,
                ..job(&a, Some(&n), vec![colour(0.3, 12.0), bottom(0.5)])
            },
            true,
        );
    }

    #[test]
    fn switching_from_guess_to_explicit_green_clears_guessed_flag_without_reprepare() {
        let (a, n) = pair(32, 32);
        let (a, n) = (Arc::new(a), Arc::new(n));
        let mut cache = Cache::default();
        let o1 = compute(
            &mut cache,
            &Job {
                green: None,
                ..job(&a, Some(&n), vec![bottom(0.5)])
            },
        )
        .unwrap()
        .unwrap();
        let guessed = o1.prepared.report.as_ref().unwrap().green;
        assert!(o1.prepared.report.as_ref().unwrap().green_guessed);
        assert_eq!(cache.prepares, 1);

        let o2 = compute(
            &mut cache,
            &Job {
                green: Some(guessed),
                ..job(&a, Some(&n), vec![bottom(0.5)])
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(cache.prepares, 1);
        let rep = o2.prepared.report.as_ref().unwrap();
        assert_eq!(rep.green, guessed);
        assert!(!rep.green_guessed);
        assert!(rep.green_sure);
    }
}
