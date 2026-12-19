//! The RNM tab: the base, the layer list, the jobs it sends, and the column of controls.
use super::blend::{decode_base, red};
use super::files::{self, rnm_png, Loaded, Plane, Recorded};
use super::worker::{Job, Output};
use super::{Input, Kind, Layer};
use crate::export::{file_name, free_name, NameCache, Planned};
use crate::from_normal::files::{source, Source};
use crate::layers::{self, guarded, named_checkbox, HeaderPress, Reorder, SlotPress};
use crate::marker::MapKind;
use crate::save::{self, Review, Saving};
use crate::settle::{self, Settle};
use crate::tab::{error_line, folder_row, hint, line, slider_row_named, Row, EXTENSIONS};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use texcore::image::Rgba32F;

pub const OPEN_BASE: &str = "Open base…";
const EMPTY: &str = "Open a base normal (_n or _cnr) to blend layers into it.";
const NO_LAYERS: &str = "No layers yet. Add one to blend it into the base.";
const ALPHA: &str = "Alpha is kept as it is.";
// Help sentences, verbatim from the spec (reports/Texalith generation modes and settings.md, lines 155-163).
const HELP_STRENGTH: &str = "Sets how strongly this layer's bumps show over the base; raise it if the detail is hard to see, and lower it if it looks pasted on.";
const HELP_DEPTH: &str = "Sets how tall this layer's bumps are; raise it if the layer barely shows, which is common with low-contrast files, and lower it if it hides the base.";
const HELP_MASK: &str = "Limits the layer to the white parts of a mask image; add one when this detail should stay off some areas.";
// The spec gives these no help text; plan 3 fixes them.
const HELP_ORDER: &str =
    "Layers blend from the top down, so each layer sits over the ones above it.";
const HELP_FLIP: &str =
    "Flips this layer's green channel; turn it on if its bumps look like dents next to the base's.";
const HELP_SHADOWS: &str = "Uses the AO map so the bent normal shows most where the surface is shadowed; without it the bend is even everywhere.";
const HELP_FOCUS: &str = "Raise it to keep the bend in the darkest crevices, and lower it to spread it into lighter areas.";

pub use crate::layers::GLYPHS;

/// What the "Add layer" menu says about a kind.
fn about(kind: Kind) -> &'static str {
    match kind {
        Kind::Bent => {
            "A bent normal map; leans the base toward it, mostly where the AO map is dark."
        }
        Kind::Bump => "A grey height image; its slopes become bumps over the base.",
        Kind::Detail => "A tangent-space normal map; its detail is laid over the base.",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Part {
    File,
    Mask,
    Ao,
}

/// One file place: a layer, by its `uid`, and which of its files.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Slot {
    pub layer: u64,
    pub part: Part,
}

pub struct LayerState {
    /// Never reused, so a file that finishes loading finds its layer after a reorder.
    pub uid: u64,
    pub set: Layer,
    /// What the strength reset goes back to.
    pub default: f32,
    pub file: Option<Loaded>,
    pub mask: Option<Plane>,
    pub ao: Option<Plane>,
}

/// What a load thread read, shaped for where it goes.
enum Read {
    /// The base's file and its image as `decode_base`d; the raw image is not kept.
    Base(Source, Arc<Rgba32F>),
    Layer(Loaded),
    /// A mask or an AO map.
    Plane(Plane),
}

/// A file being read on a thread: for the base (`None`) or a layer's file.
type Pending = (Option<Slot>, PathBuf, Receiver<Result<Read, String>>);

pub struct RnmTab {
    jobs: Sender<Job>,
    replies: Receiver<Arc<Output>>,
    /// The base file, and its image as `decode_base`d; the raw image is not kept.
    pub base: Option<(Source, Arc<Rgba32F>)>,
    /// The layers in blend order, top first.
    pub layers: Vec<LayerState>,
    pub outputs: Option<Arc<Output>>,
    /// Where Save writes; the base's folder until changed.
    pub folder: Option<PathBuf>,
    pub status: Option<Result<String, String>>,
    /// The newest job's id.
    pub jobs_sent: u64,
    /// A Save waiting on the overwrite dialog.
    pub review: Option<Review>,
    /// A Save encoding or writing on its thread.
    pub saving: Option<Saving>,
    /// The files open in the other tabs, set by the app: Save keeps them as it keeps its own sources.
    pub elsewhere: Vec<PathBuf>,
    loads: Vec<Pending>,
    /// The layers and settings of the newest job, so any change in the column sends a job. The uid is part of it, so
    /// two layers with equal settings swapping places is a change.
    sent: Option<Vec<(u64, Layer)>>,
    settle: Settle<Vec<(u64, Layer)>>,
    /// The id of the current base's first job; older outputs belong to another base.
    base_job: u64,
    next_uid: u64,
    /// The `_ao` file beside the base, for a Bent layer added later.
    sibling_ao: Option<PathBuf>,
    reorder: Reorder,
    name_cache: NameCache,
}

/// `path` hashed and decoded for `part` of a layer, or for the base (`None`); the `Err` names the file. Runs on a
/// load thread, so the base is `decode_base`d here and not on the window's thread.
fn load(path: &Path, part: Option<Part>) -> Result<Read, String> {
    let fail = |e: &dyn std::fmt::Display| format!("Could not read {}: {e}", file_name(path));
    // The header alone gives the size, so a file too large is refused before it is hashed and decoded (a 16384
    // image is 4 GB decoded). A header this cannot read is left to the decoder, which names its own error.
    if let Some(why) = texcore::load::image_size(path)
        .ok()
        .and_then(|size| files::oversize(path, size))
    {
        return Err(why);
    }
    let source = source(path).map_err(|e| fail(&e))?;
    let (mut img, _) = texcore::load::load_image(path).map_err(|e| fail(&e))?;
    if let Some(why) = files::oversize(path, (img.width, img.height)) {
        return Err(why);
    }
    crate::from_normal::open::finite(&mut img);
    Ok(match part {
        None => Read::Base(source, Arc::new(decode_base(&img))),
        Some(Part::File) => Read::Layer(Loaded {
            source,
            img: Arc::new(img),
        }),
        Some(Part::Mask | Part::Ao) => Read::Plane(Plane {
            source,
            img: Arc::new(red(&img)),
        }),
    })
}

fn pick() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Images", &EXTENSIONS)
        .pick_file()
}

/// What a click in the column asks for, applied after drawing.
enum Act {
    Choose(Slot),
    Clear(Slot),
    /// The layer at the first index goes to the second.
    Move(usize, usize),
    Remove(u64),
    Add(Kind),
}

/// A file row of `slot`: what it asks for goes to `acts`.
fn slot_row(
    ui: &mut egui::Ui,
    file: Option<&Source>,
    empty: &str,
    choose: &str,
    clear: Option<&str>,
    slot: Slot,
    acts: &mut Vec<Act>,
) {
    match layers::slot_row(ui, file, empty, choose, clear) {
        Some(SlotPress::Choose) => acts.push(Act::Choose(slot)),
        Some(SlotPress::Clear) => acts.push(Act::Clear(slot)),
        None => {}
    }
}

impl RnmTab {
    pub fn new(jobs: Sender<Job>, replies: Receiver<Arc<Output>>) -> RnmTab {
        RnmTab {
            jobs,
            replies,
            base: None,
            layers: vec![],
            outputs: None,
            folder: None,
            status: None,
            jobs_sent: 0,
            review: None,
            saving: None,
            elsewhere: vec![],
            loads: vec![],
            sent: None,
            settle: Settle::default(),
            base_job: 0,
            next_uid: 0,
            sibling_ao: None,
            reorder: Reorder::default(),
            name_cache: NameCache::default(),
        }
    }

    fn start_load(&mut self, slot: Option<Slot>, path: PathBuf, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let part = slot.map(|s| s.part);
        let file = path.clone();
        std::thread::spawn(move || {
            let _ = tx.send(guarded(&path, || load(&path, part)));
            ctx.request_repaint();
        });
        self.loads.push((slot, file, rx));
    }

    /// Reads `path` on a thread; on arrival a refused base sets the status and changes nothing else. A base still
    /// loading is dropped, so the last one opened wins; an `_msn` name is refused before anything is read.
    pub fn open_base(&mut self, path: PathBuf, ctx: &egui::Context) {
        if let Some(why) = files::refuse(&path, (0, 0)) {
            self.status = Some(Err(why));
            return;
        }
        // The pick closes the old file's dialog and status line, not the arrival: a running save may ask or report
        // while the file is read, and that answer is not the old file's dialog.
        (self.review, self.status) = (None, None);
        self.loads.retain(|(s, ..)| s.is_some());
        self.start_load(None, path, ctx);
    }

    /// Reads `path` into `slot` on a thread; on arrival it sends a job, or reports the file and leaves the slot. A
    /// file whose layer is gone by then is dropped, and so is a file still loading for the same slot: the last one
    /// chosen wins.
    pub fn fill(&mut self, slot: Slot, path: PathBuf, ctx: &egui::Context) {
        self.loads.retain(|(s, ..)| *s != Some(slot));
        self.start_load(Some(slot), path, ctx);
    }

    /// A file is still being read.
    pub fn busy(&self) -> bool {
        !self.loads.is_empty()
    }

    fn push_layer(&mut self, kind: Kind, strength: f32) -> u64 {
        self.next_uid += 1;
        let set = Layer {
            strength,
            ..Layer::new(kind)
        };
        self.layers.push(LayerState {
            uid: self.next_uid,
            set,
            default: strength,
            file: None,
            mask: None,
            ao: None,
        });
        self.next_uid
    }

    /// Adds an empty layer at the end and returns its uid. A Bent layer loads the `_ao` file beside the base.
    pub fn add_layer(&mut self, kind: Kind, ctx: &egui::Context) -> u64 {
        let uid = self.push_layer(kind, kind.default_strength());
        if let (Kind::Bent, Some(p)) = (kind, self.sibling_ao.clone()) {
            self.fill(
                Slot {
                    layer: uid,
                    part: Part::Ao,
                },
                p,
                ctx,
            );
        }
        uid
    }

    /// Takes the layer away, with any of its files still being read.
    pub fn remove_layer(&mut self, uid: u64) {
        self.loads
            .retain(|(s, ..)| s.is_none_or(|s| s.layer != uid));
        self.layers.retain(|l| l.uid != uid);
    }

    /// The layer at `from` ends at `to`; an index outside the list does nothing.
    pub fn move_layer(&mut self, from: usize, to: usize) {
        if from != to && from < self.layers.len() && to < self.layers.len() {
            let l = self.layers.remove(from);
            self.layers.insert(to, l);
        }
    }

    /// Empties a mask or an AO map, with a file still loading for it. A layer's own file is not cleared;
    /// `remove_layer` takes the layer away.
    pub fn clear(&mut self, slot: Slot) {
        if slot.part != Part::File {
            self.loads.retain(|(s, ..)| *s != Some(slot));
        }
        let Some(l) = self.layers.iter_mut().find(|l| l.uid == slot.layer) else {
            return;
        };
        let had = match slot.part {
            Part::Mask => l.mask.take().is_some(),
            Part::Ao => l.ao.take().is_some(),
            Part::File => false,
        };
        if had {
            self.submit();
        }
    }

    fn key(&self) -> Vec<(u64, Layer)> {
        self.layers.iter().map(|l| (l.uid, l.set)).collect()
    }

    /// Sends the base and every layer that has a file as a new job.
    pub fn submit(&mut self) {
        let Some((_, decoded)) = &self.base else {
            return;
        };
        self.jobs_sent += 1;
        let layers = self
            .layers
            .iter()
            .filter_map(|l| {
                let img = l.file.as_ref()?.img.clone();
                Some(Input {
                    set: l.set,
                    img,
                    mask: l.mask.as_ref().map(|m| m.img.clone()),
                    ao: l.ao.as_ref().map(|a| a.img.clone()),
                })
            })
            .collect();
        let job = Job {
            id: self.jobs_sent,
            base: decoded.clone(),
            layers,
        };
        self.sent = Some(self.key());
        let _ = self.jobs.send(job);
    }

    /// Takes every output queued. Any output of the current base newer than the one shown is shown, so the view keeps
    /// moving while newer jobs wait; Save still waits for the newest job. True when new outputs arrived.
    pub fn drain(&mut self) -> bool {
        let mut new = false;
        loop {
            match self.replies.try_recv() {
                Ok(o) => {
                    if o.id >= self.base_job
                        && self.outputs.as_ref().is_none_or(|cur| o.id > cur.id)
                    {
                        self.outputs = Some(o);
                        new = true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // The blend thread is gone; only a job still waiting on it needs saying.
                    if self.jobs_sent > 0
                        && self.outputs.as_ref().map(|o| o.id) != Some(self.jobs_sent)
                    {
                        self.status = Some(Err("Blending stopped. Restart Texalith.".into()));
                    }
                    break;
                }
            }
        }
        new
    }

    fn accept_base(&mut self, source: Source, decoded: Arc<Rgba32F>, ctx: &egui::Context) {
        let path = source.path.clone();
        if let Some(why) = files::refuse(&path, (decoded.width, decoded.height)) {
            self.status = Some(Err(why));
            return;
        }
        // Layer files still loading were chosen for the old base.
        self.loads.retain(|(s, ..)| s.is_none());
        if matches!(self.status, Some(Err(_))) {
            self.status = None;
        }
        self.layers.clear();
        // A running save is left to finish: it reports, or asks, when it is done.
        self.outputs = None;
        self.folder = path.parent().map(PathBuf::from);
        self.base = Some((source, decoded));
        self.base_job = self.jobs_sent + 1;
        let found = files::siblings(&path);
        self.sibling_ao = found.ao;
        for f in found.layers {
            let uid = self.push_layer(f.kind, f.strength);
            self.fill(
                Slot {
                    layer: uid,
                    part: Part::File,
                },
                f.file,
                ctx,
            );
            if let Some(m) = f.mask {
                self.fill(
                    Slot {
                        layer: uid,
                        part: Part::Mask,
                    },
                    m,
                    ctx,
                );
            }
            if let (Kind::Bent, Some(a)) = (f.kind, self.sibling_ao.clone()) {
                self.fill(
                    Slot {
                        layer: uid,
                        part: Part::Ao,
                    },
                    a,
                    ctx,
                );
            }
        }
        self.submit();
    }

    fn poll_loads(&mut self, ctx: &egui::Context) {
        let mut arrived = vec![];
        self.loads.retain(|(slot, _, rx)| match rx.try_recv() {
            Ok(r) => {
                arrived.push((*slot, r));
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        let mut changed = false;
        for (slot, r) in arrived {
            match (slot, r) {
                (Some(s), Err(e)) => {
                    if self.layers.iter().any(|x| x.uid == s.layer) {
                        self.status = Some(Err(e));
                    }
                }
                (None, Err(e)) => self.status = Some(Err(e)),
                (None, Ok(Read::Base(source, decoded))) => self.accept_base(source, decoded, ctx),
                (Some(s), Ok(read)) => {
                    // A layer removed while its file was read has no place for it.
                    let Some(layer) = self.layers.iter_mut().find(|x| x.uid == s.layer) else {
                        continue;
                    };
                    match (s.part, read) {
                        (Part::File, Read::Layer(l)) => layer.file = Some(l),
                        (Part::Mask, Read::Plane(p)) => layer.mask = Some(p),
                        (Part::Ao, Read::Plane(p)) => layer.ao = Some(p),
                        // `load` shapes what it read by the part it was given.
                        _ => continue,
                    }
                    changed = true;
                }
                (None, Ok(_)) => {}
            }
        }
        if changed {
            self.submit();
        }
    }

    pub fn draw_column(&mut self, ui: &mut egui::Ui) {
        save::poll(&mut self.saving, &mut self.review, &mut self.status);
        self.poll_loads(ui.ctx());
        let dropped = ui
            .ctx()
            .input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(p) = dropped {
            self.open_base(p, ui.ctx());
        }
        let mut acts = vec![];
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        if self.base.is_some() {
            // Save stays in view below the scrolling rows (egui-ui-rules 1.5).
            egui::Panel::bottom("rnm-save").show(ui, |ui| {
                ui.add_space(4.0);
                self.save_rows(ui);
                ui.add_space(4.0);
            });
        } else {
            ui.skip_ahead_auto_ids(1);
        }
        ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
        // Its own id: the Material column shares this panel and would otherwise reset this scroll.
        egui::ScrollArea::both()
            .id_salt("rnm-column")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.heading("RNM");
                self.base_rows(ui);
                if self.base.is_some() {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Layers").strong());
                        hint(ui, "Layers", HELP_ORDER);
                    });
                    if self.layers.is_empty() {
                        ui.scope(|ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            ui.weak(NO_LAYERS);
                        });
                    }
                    let blocks: Vec<egui::Rect> = (0..self.layers.len())
                        .map(|i| self.layer_rows(ui, i, &mut acts))
                        .collect();
                    ui.add_space(8.0);
                    let add = ui.menu_button("Add layer", |ui| {
                        for kind in Kind::ALL {
                            if ui.button(kind.name()).on_hover_text(about(kind)).clicked() {
                                acts.push(Act::Add(kind));
                            }
                        }
                    });
                    let uids: Vec<u64> = self.layers.iter().map(|l| l.uid).collect();
                    if let Some((from, to)) =
                        self.reorder
                            .rows(ui, &uids, &blocks, add.response.rect.bottom())
                    {
                        acts.push(Act::Move(from, to));
                    }
                    ui.add_space(8.0);
                    line(ui, ALPHA);
                }
                ui.add_space(8.0);
            });
        for a in acts {
            match a {
                Act::Choose(s) => {
                    if let Some(p) = pick() {
                        self.fill(s, p, ui.ctx());
                    }
                }
                Act::Clear(s) => self.clear(s),
                Act::Move(from, to) => self.move_layer(from, to),
                Act::Remove(uid) => self.remove_layer(uid),
                // The layer is added only when a file is picked.
                Act::Add(kind) => {
                    if let Some(p) = pick() {
                        let uid = self.add_layer(kind, ui.ctx());
                        self.fill(
                            Slot {
                                layer: uid,
                                part: Part::File,
                            },
                            p,
                            ui.ctx(),
                        );
                    }
                }
            }
        }
        let open_files: Vec<PathBuf> = if self.review.is_some() {
            [self.open_files(), self.elsewhere.clone()].concat()
        } else {
            Vec::new()
        };
        save::poll_dialog(ui.ctx(), &mut self.review, &mut self.saving, || open_files);
        let key = self.key();
        let pending = self.base.is_some() && self.sent.as_ref() != Some(&key);
        if settle::due(ui, &mut self.settle, pending, &key) {
            self.submit();
        } else if pending
            && self.jobs_sent >= self.base_job
            && self.outputs.as_ref().map(|o| o.id) != Some(self.jobs_sent)
        {
            // A job for older settings is still out, and showing its result would stall the drag. With `sent` empty a
            // job follows even when the slider comes back to the value that job had.
            self.base_job = self.jobs_sent + 1;
            self.sent = None;
        }
    }

    fn base_rows(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        if ui.button(OPEN_BASE).clicked() {
            if let Some(p) = pick() {
                self.open_base(p, ui.ctx());
            }
        }
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Opening…");
            });
        }
        match &self.base {
            Some((s, _)) => {
                ui.add(
                    egui::Label::new(egui::RichText::new(file_name(&s.path)).strong()).truncate(),
                )
                .on_hover_text(s.path.display().to_string());
            }
            None => {
                line(ui, EMPTY);
                // With no base there is no Save area, so a refusal or a failed read shows here.
                if let Some(Err(e)) = &self.status {
                    error_line(ui, e);
                }
            }
        }
    }

    /// One layer's block: its header, its file, and every setting it has. Returns the block's rectangle.
    fn layer_rows(&mut self, ui: &mut egui::Ui, i: usize, acts: &mut Vec<Act>) -> egui::Rect {
        let count = self.layers.len();
        let l = &mut self.layers[i];
        let (n, uid, kind) = (i + 1, l.uid, l.set.kind);
        let slot = |part| Slot { layer: uid, part };
        // Keyed by the uid, so a slider keeps its state when its layer moves.
        ui.push_id(uid, |ui| {
            ui.add_space(6.0);
            ui.separator();
            match layers::header(
                ui,
                "rnm-drag-layer",
                uid,
                n,
                kind.name(),
                true,
                i > 0,
                i + 1 < count,
            ) {
                Some(HeaderPress::Remove) => acts.push(Act::Remove(uid)),
                Some(HeaderPress::Down) => acts.push(Act::Move(i, i + 1)),
                Some(HeaderPress::Up) => acts.push(Act::Move(i, i.saturating_sub(1))),
                None => {}
            }
            slot_row(
                ui,
                l.file.as_ref().map(|f| &f.source),
                "None",
                &format!("Choose file for layer {n}"),
                None,
                slot(Part::File),
                acts,
            );
            if l.file.is_none() {
                return;
            }
            let row = if kind == Kind::Bump {
                // Stored as k, shown as 2k: the bump's height in texels, which the label says once.
                Row {
                    name: "Strength (texels)",
                    range: 0.0..=2.0,
                    default: l.default,
                    help: HELP_DEPTH,
                    scale: 2.0,
                    suffix: "",
                    decimals: 2,
                    log: false,
                }
            } else {
                Row {
                    name: "Strength",
                    range: 0.0..=2.0,
                    default: l.default,
                    help: HELP_STRENGTH,
                    scale: 1.0,
                    suffix: "",
                    decimals: 2,
                    log: false,
                }
            };
            slider_row_named(
                ui,
                &row,
                &mut l.set.strength,
                &format!("Layer {n} strength"),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                named_checkbox(
                    ui,
                    &mut l.set.flip,
                    "Flip this layer",
                    &format!("Flip layer {n}"),
                );
                hint(ui, &format!("Layer {n} flip"), HELP_FLIP);
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Where it applies");
                hint(ui, &format!("Layer {n} mask"), HELP_MASK);
            });
            let (choose, clear) = (
                format!("Choose mask for layer {n}"),
                format!("Clear mask for layer {n}"),
            );
            slot_row(
                ui,
                l.mask.as_ref().map(|m| &m.source),
                "No mask",
                &choose,
                Some(&clear),
                slot(Part::Mask),
                acts,
            );
            if kind != Kind::Bent {
                return;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                named_checkbox(
                    ui,
                    &mut l.set.use_ao,
                    "Bend mostly in shadows",
                    &format!("Bend layer {n} mostly in shadows"),
                );
                hint(
                    ui,
                    &format!("Layer {n} bend mostly in shadows"),
                    HELP_SHADOWS,
                );
            });
            if l.set.use_ao {
                ui.label("AO map");
                let (choose, clear) = (
                    format!("Choose AO map for layer {n}"),
                    format!("Clear AO map for layer {n}"),
                );
                slot_row(
                    ui,
                    l.ao.as_ref().map(|a| &a.source),
                    "No AO map",
                    &choose,
                    Some(&clear),
                    slot(Part::Ao),
                    acts,
                );
                let row = Row {
                    name: "Focus on crevices",
                    range: 0.1..=8.0,
                    default: 1.5,
                    help: HELP_FOCUS,
                    scale: 1.0,
                    suffix: "",
                    decimals: 2,
                    log: true,
                };
                slider_row_named(
                    ui,
                    &row,
                    &mut l.set.ao_power,
                    &format!("Layer {n} focus on crevices"),
                );
            }
        })
        .response
        .rect
    }

    fn base_path(&self) -> Option<&Path> {
        self.base.as_ref().map(|(s, _)| s.path.as_path())
    }

    /// The files this tab has open: the base first, then every layer's files, then those still being read.
    pub fn open_files(&self) -> Vec<PathBuf> {
        self.open_file_paths().map(Path::to_path_buf).collect()
    }

    /// Borrows every open file path without allocating.
    pub fn open_file_paths(&self) -> impl Iterator<Item = &Path> + Clone {
        let files = self
            .layers
            .iter()
            .flat_map(|l| {
                [
                    l.file.as_ref().map(|f| f.source.path.as_path()),
                    l.mask.as_ref().map(|m| m.source.path.as_path()),
                    l.ao.as_ref().map(|a| a.source.path.as_path()),
                ]
            })
            .flatten();
        let loading = self.loads.iter().map(|(_, p, _)| p.as_path());
        self.base_path().into_iter().chain(files).chain(loading)
    }

    /// The output's file name in the save folder: the first numbered name that is no file open in Texalith.
    fn save_name(&self) -> Option<String> {
        let (b, f) = (self.base_path()?, self.folder.as_ref()?);
        let taken: Vec<&Path> = self
            .open_file_paths()
            .chain(self.elsewhere.iter().map(PathBuf::as_path))
            .collect();
        Some(free_name(f, &files::out_name(b), &taken))
    }

    fn save_rows(&mut self, ui: &mut egui::Ui) {
        folder_row(ui, &mut self.folder);
        let has_name =
            if let (Some((base, _)), Some(f)) = (self.base.as_ref(), self.folder.as_ref()) {
                let b = base.path.as_path();
                let files = self
                    .layers
                    .iter()
                    .flat_map(|l| {
                        [
                            l.file.as_ref().map(|f| f.source.path.as_path()),
                            l.mask.as_ref().map(|m| m.source.path.as_path()),
                            l.ao.as_ref().map(|a| a.source.path.as_path()),
                        ]
                    })
                    .flatten();
                let loading = self.loads.iter().map(|(_, p, _)| p.as_path());
                let taken = std::iter::once(b)
                    .chain(files)
                    .chain(loading)
                    .chain(self.elsewhere.iter().map(PathBuf::as_path));
                self.name_cache
                    .get(f, b, false, taken, || files::out_name(b));
                true
            } else {
                false
            };
        let ready = self
            .outputs
            .as_ref()
            .is_some_and(|o| o.id == self.jobs_sent)
            && !self.busy()
            && has_name
            && self.saving.is_none();
        let save = ui.add_enabled(ready, egui::Button::new("Save"));
        let clicked = save
            .on_hover_ui(|ui| {
                ui.label(format!(
                    "Saves as {}",
                    self.name_cache.cached().unwrap_or_default()
                ));
            })
            .clicked();
        if clicked {
            self.save(ui.ctx());
        }
        save::status_row(ui, self.saving.is_some(), &self.status);
    }

    /// Encodes and writes on a thread (`save::start`): at once when nothing on disk needs a choice, otherwise the
    /// dialog opens when the thread answers.
    fn save(&mut self, ctx: &egui::Context) {
        let (Some((base, _)), Some(out), Some(f), Some(name)) =
            (&self.base, &self.outputs, &self.folder, self.save_name())
        else {
            return;
        };
        let (base, out, path) = (base.clone(), out.clone(), f.join(&name));
        // Only a layer with a file is blended, so only those are recorded.
        let layers: Vec<(Layer, Source, Option<Source>, Option<Source>)> = self
            .layers
            .iter()
            .filter_map(|l| {
                let of = |p: &Option<Plane>| p.as_ref().map(|p| p.source.clone());
                Some((
                    l.set,
                    l.file.as_ref()?.source.clone(),
                    of(&l.mask),
                    of(&l.ao),
                ))
            })
            .collect();
        let sources = [self.open_files(), self.elsewhere.clone()].concat();
        self.status = None;
        self.saving = Some(save::start(
            ctx,
            sources,
            save::says_one(f.clone(), name),
            move || {
                let recorded: Vec<Recorded> = layers
                    .iter()
                    .map(|(set, file, mask, ao)| Recorded {
                        set: *set,
                        file,
                        mask: mask.as_ref(),
                        ao: ao.as_ref(),
                    })
                    .collect();
                let bytes = rnm_png(out.size.0, out.size.1, &out.px, &base, &recorded);
                vec![(MapKind::Rnm, Planned { path, bytes })]
            },
        ));
    }
}
