//! The Roughness tab: the albedo and the normal, the layer list, the jobs it sends, and the column of controls.
use super::files::{self, rough_png, settings_json};
use super::view::{self, Show};
use super::worker::{Job, JobLayer, Output, Reply};
use super::{out_size, Amounts, Layer, Mask, Settings, DARK_RECESSED};
use crate::export::{file_name, free_name, NameCache, Planned};
use crate::from_normal::files::{source, Source};
use crate::from_normal::master::{Edges, Green};
use crate::from_normal::MAX_SIZE;
use crate::layers::{self, guarded, HeaderPress, Reorder, SlotPress};
use crate::marker::MapKind;
use crate::rnm::blend::red;
use crate::rnm::files::Plane;
use crate::save::{self, Review, Saving};
use crate::settle::{self, Settle};
use crate::tab::{
    error_line, faint, folder_row, hint, line, slider_row_named, warn, Row, EXTENSIONS,
    HELP_GREEN_IN, SEAM_HINT,
};
use crate::view2d;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use texcore::image::Rgba32F;

pub const OPEN_ALBEDO: &str = "Open albedo…";
const EMPTY: &str = "Open an albedo (the colour map) to make a roughness map from it.";
const WORKING: &str = "Making the roughness map…";
const STRETCHED: &str = "The normal has another shape than the albedo, so it is stretched to fit.";
const NEEDS_NORMAL: &str = "Height, Edges and Crevices need a normal map.";
const NO_RANGE: &str = "This texture has no range in";
pub const PRESET: &str = "Dark and recessed is rougher";
const HELP_ORDER: &str = "A layer covers the ones below it where its mask is white. The bottom layer covers the whole texture.";
const HELP_TILING: &str = "Says whether opposite edges join up; leave it on Repeats for tiling textures, and choose Does not repeat only for a crop or single photo.";
const HELP_BASE: &str = "Sets the roughness of this layer's area, from 0 for mirror smooth to 1 for fully matte; set it first, in the 3D view, because the level matters more than any detail.";
const HELP_PRESET: &str = "A mild start measured on game textures, where it beat a flat map on two sets in three: dark parts and crevices get rougher, edges smoother. Base is left as it is.";
const HELP_BRIGHTNESS: &str = "Right makes the bright parts of the albedo rougher, left makes them smoother; which way is right depends on the material, so try both.";
const HELP_FINE: &str = "Uses the albedo's fine grain without its broad light and dark areas; right makes bright specks rougher, left makes them smoother.";
const HELP_HEIGHT: &str = "Uses the height solved from the normal; right makes raised parts rougher, left makes them smoother.";
const HELP_EDGES: &str = "Uses the normal's edges; right makes raised edges rougher and creases smoother, left makes edges smoother, as wear does.";
const HELP_CREVICES: &str = "Uses the narrow dips in the height; right makes crevices rougher, as dirt does, and left makes them smoother.";
const HELP_TOLERANCE: &str = "Sets how far a colour may be from the picked one and still be fully inside the mask; raise it if the mask has holes, and lower it if it spills onto other materials.";
const HELP_SOFTNESS: &str = "Sets how wide the fade at the mask's edge is; raise it if the border shows as a line, and set it to 0 for a hard edge.";
const HELP_INVERT: &str = "Uses the black parts of the mask image and not the white.";
const HELP_METAL: &str = "Lights the white parts of this mask as metal in the 3D view. Preview only: no metal map is saved.";
const HELP_SOFTEN: &str = "Blurs the finished map; raise it if the roughness looks noisier than the surface, and leave it at 0 to keep every detail.";
const HELP_LOWEST: &str =
    "Nothing in the map goes below this. Community Shaders reads anything under 0.04 as 0.04.";
const HELP_HIGHEST: &str = "Nothing in the map goes above this.";

/// The five amounts in signal order: the row's name and its help.
const AMOUNTS: [(&str, &str); 5] = [
    ("Brightness", HELP_BRIGHTNESS),
    ("Fine detail", HELP_FINE),
    ("Height", HELP_HEIGHT),
    ("Edges", HELP_EDGES),
    ("Crevices", HELP_CREVICES),
];

/// Where a file being read goes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Place {
    Albedo,
    Normal,
    Mask(u64),
}

pub struct LayerState {
    /// Never reused, so a mask that finishes loading finds its layer after a reorder.
    pub uid: u64,
    pub set: Layer,
    /// The mask image of a `Mask::Image` layer.
    pub plane: Option<Plane>,
}

/// What a load thread read, shaped for where it goes.
enum Read {
    /// The albedo or the normal.
    Image(Source, Arc<Rgba32F>),
    /// A mask: its red channel.
    Plane(Plane),
}

type Pending = (Place, u64, PathBuf, Receiver<Result<Read, String>>);

/// One reading of the files, and the flag every job made from it carries. A recipe change keeps it; another file,
/// Tiling or the normal's green sets the flag and starts a new one.
struct Reading {
    albedo: Arc<Rgba32F>,
    normal: Option<Arc<Rgba32F>>,
    edges: Edges,
    green: Option<Green>,
    stop: Arc<AtomicBool>,
}

/// Everything a job is made from but the files: a change in it sends a job. The uid is part of it, so two layers
/// with equal settings swapping places is a change.
type Key = (Vec<(u64, Layer)>, [f32; 3], Edges, Option<Green>);

pub struct RoughTab {
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
    pub albedo: Option<(Source, Arc<Rgba32F>)>,
    pub normal: Option<(Source, Arc<Rgba32F>)>,
    pub edges: Edges,
    /// The normal's green: `None` lets the worker guess.
    pub green: Option<Green>,
    /// Top first; the last is the whole-texture layer and is always there once an albedo is open.
    pub layers: Vec<LayerState>,
    pub soften: f32,
    pub lowest: f32,
    pub highest: f32,
    pub outputs: Option<Arc<Output>>,
    /// Where Save writes; the albedo's folder until changed.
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
    /// What the 2D view shows.
    pub show: Show,
    /// The 2D view draws the image 2 x 2.
    pub repeat: bool,
    /// The layer the next click on the 2D albedo sets the colour of.
    pub picking: Option<u64>,
    loads: Vec<Pending>,
    /// What the newest job was made from.
    sent: Option<Key>,
    settle: Settle<Key>,
    cancel: Option<Arc<AtomicBool>>,
    /// What the newest job reads.
    reading: Option<Reading>,
    running: bool,
    last_draft: bool,
    /// A slider is held this frame, so a job sent now is a draft.
    dragging: bool,
    /// A colour was changed in its picker and the pointer is still down. The picker says so only in the frames the
    /// colour moves, and a job goes out once it has rested.
    colour_held: bool,
    next_uid: u64,
    reorder: Reorder,
    /// A press in the column needs the 2D view; the app takes it.
    want_flat: bool,
    /// The 2D view's own textures: the albedo's, made once per albedo, and the map or mask last shown with the
    /// output it came from.
    tex_albedo: Option<egui::TextureHandle>,
    tex_map: Option<((Show, u64), egui::TextureHandle)>,
    name_cache: NameCache,
    albedo_gen: u64,
}

/// `path` hashed and decoded for `place`; the `Err` names the file. Runs on a load thread.
fn load(path: &Path, place: Place) -> Result<Read, String> {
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
    let (img, _) = texcore::load::load_image(path).map_err(|e| fail(&e))?;
    if let Some(why) = files::oversize(path, (img.width, img.height)) {
        return Err(why);
    }
    Ok(match place {
        Place::Mask(_) => Read::Plane(Plane {
            source,
            img: Arc::new(red(&img)),
        }),
        Place::Albedo | Place::Normal => Read::Image(source, Arc::new(img)),
    })
}

fn pick() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Images", &EXTENSIONS)
        .pick_file()
}

/// What a click in the column asks for, applied after drawing.
enum Act {
    ChooseNormal,
    ClearNormal,
    Preset(u64),
    AddColour,
    AddImage,
    ChooseMask(u64),
    Remove(u64),
    Move(usize, usize),
    Pick(u64),
    ShowMask(u64),
}

fn amount(a: &mut Amounts, k: usize) -> &mut f32 {
    match k {
        0 => &mut a.brightness,
        1 => &mut a.fine_detail,
        2 => &mut a.height,
        3 => &mut a.edges,
        _ => &mut a.crevices,
    }
}

fn row<'a>(
    name: &'a str,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    help: &'a str,
    decimals: usize,
) -> Row<'a> {
    Row {
        name,
        range,
        default,
        help,
        scale: 1.0,
        suffix: "",
        decimals,
        log: false,
    }
}

impl RoughTab {
    pub fn new(jobs: Sender<Job>, replies: Receiver<Reply>) -> RoughTab {
        RoughTab {
            jobs,
            replies,
            albedo: None,
            normal: None,
            edges: Edges::Repeats,
            green: None,
            layers: vec![],
            soften: 0.0,
            lowest: 0.0,
            highest: 1.0,
            outputs: None,
            folder: None,
            status: None,
            jobs_sent: 0,
            review: None,
            saving: None,
            elsewhere: vec![],
            show: Show::Roughness,
            repeat: false,
            picking: None,
            loads: vec![],
            sent: None,
            settle: Settle::default(),
            cancel: None,
            reading: None,
            running: false,
            last_draft: false,
            dragging: false,
            colour_held: false,
            next_uid: 0,
            reorder: Reorder::default(),
            want_flat: false,
            tex_albedo: None,
            tex_map: None,
            name_cache: NameCache::default(),
            albedo_gen: 0,
        }
    }

    fn start_load(&mut self, place: Place, path: PathBuf, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let file = path.clone();
        std::thread::spawn(move || {
            let _ = tx.send(guarded(&path, || load(&path, place)));
            ctx.request_repaint();
        });
        self.loads.push((place, self.albedo_gen, file, rx));
    }

    /// Reads `path` on a thread. On arrival the layers and settings are reset and the `_n` file beside it is read.
    /// An albedo still loading is dropped, so the last one opened wins.
    pub fn open_albedo(&mut self, path: PathBuf, ctx: &egui::Context) {
        // The pick closes the old file's dialog and status line, not the arrival: a running save may ask or report
        // while the file is read, and that answer is not the old file's dialog.
        (self.review, self.status) = (None, None);
        self.loads.retain(|(p, ..)| *p != Place::Albedo);
        self.start_load(Place::Albedo, path, ctx);
    }

    /// Reads `path` into `Place::Normal` or `Place::Mask(uid)` on a thread; the last file chosen for a place wins.
    /// On arrival it sends a job, or reports the file and leaves the place as it was. A model-space normal is
    /// refused before anything is read.
    pub fn fill(&mut self, place: Place, path: PathBuf, ctx: &egui::Context) {
        if place == Place::Albedo {
            return self.open_albedo(path, ctx);
        }
        if let (Place::Normal, Some(why)) = (place, files::refuse_normal(&path)) {
            self.status = Some(Err(why));
            return;
        }
        self.loads.retain(|(p, ..)| *p != place);
        self.start_load(place, path, ctx);
    }

    /// Takes the normal away, with a file still being read for it.
    pub fn clear_normal(&mut self) {
        let loading = self.loads.iter().any(|(p, ..)| *p == Place::Normal);
        self.loads.retain(|(p, ..)| *p != Place::Normal);
        if self.normal.take().is_some() || (loading && self.sent.is_none()) {
            self.submit(false);
        }
    }

    fn add_layer(&mut self, mask: Mask) -> u64 {
        self.next_uid += 1;
        let base = self
            .layers
            .last()
            .map_or(Settings::default().layers[0].base, |l| l.set.base);
        self.layers.insert(
            0,
            LayerState {
                uid: self.next_uid,
                set: Layer {
                    mask,
                    base,
                    amounts: Amounts::default(),
                },
                plane: None,
            },
        );
        self.next_uid
    }

    /// A `Mask::Colour` layer on top: mid-grey, Tolerance 10, Softness 10, the bottom layer's Base, amounts 0.
    pub fn add_colour_layer(&mut self) -> u64 {
        self.add_layer(Mask::Colour {
            rgb: [0.5; 3],
            tolerance: 10.0,
            softness: 10.0,
        })
    }

    /// A `Mask::Image { invert: false, metal: false }` layer on top with no file yet, the bottom layer's Base.
    pub fn add_image_layer(&mut self) -> u64 {
        self.add_layer(Mask::Image {
            invert: false,
            metal: false,
        })
    }

    /// Takes the layer away, with a mask file still being read for it. The bottom layer stays.
    pub fn remove_layer(&mut self, uid: u64) {
        let Some(i) = self.layers.iter().position(|l| l.uid == uid) else {
            return;
        };
        if i + 1 == self.layers.len() {
            return;
        }
        self.layers.remove(i);
        self.loads.retain(|(p, ..)| *p != Place::Mask(uid));
    }

    /// The layer at `from` ends at `to`. The bottom layer does not move and nothing goes below it.
    pub fn move_layer(&mut self, from: usize, to: usize) {
        let bottom = self.layers.len().saturating_sub(1);
        if from >= bottom || to >= bottom || from == to {
            return;
        }
        let l = self.layers.remove(from);
        self.layers.insert(to, l);
    }

    /// A file is still being read.
    pub fn busy(&self) -> bool {
        !self.loads.is_empty()
    }

    /// A job runs whose output is not here yet.
    pub fn running(&self) -> bool {
        self.running
    }

    fn key(&self) -> Key {
        (
            self.layers.iter().map(|l| (l.uid, l.set.clone())).collect(),
            [self.soften, self.lowest, self.highest],
            self.edges,
            self.green,
        )
    }

    /// Sends the files and the column's settings as a new job and cancels the one before it.
    pub fn submit(&mut self, draft: bool) {
        let Some(albedo) = self.albedo.as_ref().map(|(_, a)| a.clone()) else {
            return;
        };
        let normal = self.normal.as_ref().map(|(_, n)| n.clone());
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
        }
        let same = |a: &Option<Arc<Rgba32F>>, b: &Option<Arc<Rgba32F>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let kept = |r: &Reading| {
            Arc::ptr_eq(&r.albedo, &albedo)
                && same(&r.normal, &normal)
                && r.edges == self.edges
                && r.green == self.green
        };
        if !self.reading.as_ref().is_some_and(kept) {
            self.stop_reading();
            let stop = Arc::new(AtomicBool::new(false));
            self.reading = Some(Reading {
                albedo: albedo.clone(),
                normal: normal.clone(),
                edges: self.edges,
                green: self.green,
                stop,
            });
        }
        let stop = self.reading.as_ref().expect("made above").stop.clone();
        self.jobs_sent += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let layers = self
            .layers
            .iter()
            .map(|l| JobLayer {
                uid: l.uid,
                set: l.set.clone(),
                plane: l.plane.as_ref().map(|p| p.img.clone()),
            })
            .collect();
        let job = Job {
            id: self.jobs_sent,
            albedo,
            normal,
            edges: self.edges,
            green: self.green,
            layers,
            soften: self.soften,
            lowest: self.lowest,
            highest: self.highest,
            draft,
            cancel: cancel.clone(),
            stop,
        };
        (self.cancel, self.running) = (Some(cancel), true);
        self.sent = Some(self.key());
        self.last_draft = draft;
        let _ = self.jobs.send(job);
    }

    /// The work on the files the last jobs read is of no use any more.
    fn stop_reading(&mut self) {
        if let Some(r) = self.reading.take() {
            r.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Cancels the job that is out and leaves no reply with the newest id: what is still on its way is not shown.
    fn retire(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.stop_reading();
        // The thread may be past its last cancel check and still answer: no reply has this id.
        self.jobs_sent += 1;
        (self.sent, self.running, self.last_draft) = (None, false, false);
    }

    /// Takes every reply queued; only the newest job's counts. True when a new output arrived.
    pub fn drain(&mut self) -> bool {
        let mut new = false;
        loop {
            match self.replies.try_recv() {
                Ok(Reply::Done(o)) if o.id == self.jobs_sent => {
                    self.outputs = Some(Arc::from(o));
                    self.running = false;
                    new = true;
                }
                Ok(Reply::Failed { id, message }) if id == self.jobs_sent => {
                    self.status = Some(Err(message));
                    self.running = false;
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.running {
                        self.running = false;
                        self.status = Some(Err(
                            "Making the roughness map stopped. Restart Texalith.".into(),
                        ));
                    }
                    break;
                }
            }
        }
        new
    }

    fn accept_albedo(&mut self, source: Source, img: Arc<Rgba32F>, ctx: &egui::Context) {
        let path = source.path.clone();
        // Files still loading were chosen for the old albedo, and its job's map is not this one's.
        self.albedo_gen += 1;
        self.loads.clear();
        if matches!(self.status, Some(Err(_))) {
            self.status = None;
        }
        self.retire();
        let fresh = Settings::default();
        self.next_uid += 1;
        self.layers = vec![LayerState {
            uid: self.next_uid,
            set: fresh.layers[0].clone(),
            plane: None,
        }];
        (self.soften, self.lowest, self.highest) = (fresh.soften, fresh.lowest, fresh.highest);
        (self.edges, self.green, self.normal) = (Edges::Repeats, None, None);
        // A running save is left to finish: it reports, or asks, when it is done.
        self.outputs = None;
        (self.picking, self.tex_albedo, self.tex_map) = (None, None, None);
        self.folder = path.parent().map(PathBuf::from);
        self.albedo = Some((source, img));
        match files::sibling_normal(&path) {
            // The first job waits for it (`waits_for_normal`), so a set with a normal is prepared once.
            Some(n) => self.fill(Place::Normal, n, ctx),
            None => self.submit(false),
        }
        if !self.busy() {
            // The normal beside it was refused by its name.
            self.submit_first();
        }
    }

    /// The first job of this albedo, if none went out yet.
    fn submit_first(&mut self) {
        if self.sent.is_none() {
            self.submit(false);
        }
    }

    /// The albedo's first job is held while the normal beside it is read.
    fn waits_for_normal(&self) -> bool {
        self.sent.is_none() && self.loads.iter().any(|(p, ..)| *p == Place::Normal)
    }

    fn poll_loads(&mut self, ctx: &egui::Context) {
        let mut arrived = vec![];
        self.loads
            .retain(|(place, gen, _, rx)| match rx.try_recv() {
                Ok(r) => {
                    arrived.push((*place, *gen, Some(r)));
                    false
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => {
                    arrived.push((*place, *gen, None));
                    false
                }
            });
        for (place, gen, r) in arrived {
            if place != Place::Albedo && gen != self.albedo_gen {
                continue;
            }
            match (place, r) {
                (Place::Albedo, Some(Ok(Read::Image(source, img)))) => {
                    self.accept_albedo(source, img, ctx)
                }
                (Place::Normal, Some(Ok(Read::Image(source, img)))) => {
                    self.normal = Some((source, img));
                    self.submit(false);
                }
                (Place::Mask(uid), Some(Ok(Read::Plane(plane)))) => {
                    // A layer removed while its mask was read has no place for it.
                    let Some(l) = self.layers.iter_mut().find(|l| l.uid == uid) else {
                        continue;
                    };
                    l.plane = Some(plane);
                    self.submit(false);
                }
                (place, r) => {
                    if let Some(Err(e)) = r {
                        self.status = Some(Err(e));
                    }
                    // The normal beside a new albedo could not be read: its map is made without one.
                    if place == Place::Normal && self.albedo.is_some() {
                        self.submit_first();
                    }
                }
            }
        }
    }

    pub fn draw_column(&mut self, ui: &mut egui::Ui) {
        save::poll(&mut self.saving, &mut self.review, &mut self.status);
        self.poll_loads(ui.ctx());
        let dropped = ui
            .ctx()
            .input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(p) = dropped {
            self.open_albedo(p, ui.ctx());
        }
        self.dragging = false;
        let mut acts = vec![];
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        if self.albedo.is_some() {
            // Save stays in view below the scrolling rows (egui-ui-rules 1.5).
            egui::Panel::bottom("rough-save").show(ui, |ui| {
                ui.add_space(4.0);
                self.save_rows(ui);
                ui.add_space(4.0);
            });
        } else {
            ui.skip_ahead_auto_ids(1);
        }
        ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
        // Its own id: the other columns share this panel and would otherwise reset this scroll.
        egui::ScrollArea::both()
            .id_salt("rough-column")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.heading("Roughness");
                self.source_rows(ui);
                if self.albedo.is_some() {
                    self.normal_rows(ui, &mut acts);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Layers").strong());
                        hint(ui, "Layers", HELP_ORDER);
                    });
                    let blocks: Vec<egui::Rect> = (0..self.layers.len())
                        .map(|i| self.layer_rows(ui, i, &mut acts))
                        .collect();
                    ui.add_space(8.0);
                    ui.menu_button("Add layer", |ui| {
                        if ui.button("By colour").clicked() {
                            acts.push(Act::AddColour);
                        }
                        if ui.button("By mask image…").clicked() {
                            acts.push(Act::AddImage);
                        }
                    });
                    // The bottom layer is no part of the drag: nothing lands on it or below it.
                    if let Some((bottom, movable)) = blocks.split_last() {
                        let uids: Vec<u64> = self
                            .layers
                            .iter()
                            .take(movable.len())
                            .map(|l| l.uid)
                            .collect();
                        if let Some((from, to)) =
                            self.reorder.rows(ui, &uids, movable, bottom.top())
                        {
                            acts.push(Act::Move(from, to));
                        }
                    }
                    self.whole_rows(ui);
                }
                ui.add_space(8.0);
            });
        for a in acts {
            match a {
                Act::ChooseNormal => {
                    if let Some(p) = pick() {
                        self.fill(Place::Normal, p, ui.ctx());
                    }
                }
                Act::ClearNormal => self.clear_normal(),
                Act::Preset(uid) => {
                    if let Some(l) = self.layers.iter_mut().find(|l| l.uid == uid) {
                        l.set.amounts = DARK_RECESSED;
                    }
                }
                Act::AddColour => {
                    // Mid-grey masks nothing useful, so the new layer asks for its colour at once.
                    let uid = self.add_colour_layer();
                    (self.picking, self.want_flat) = (Some(uid), true);
                }
                Act::Pick(uid) => (self.picking, self.want_flat) = (Some(uid), true),
                Act::ShowMask(uid) => {
                    (self.show, self.picking, self.want_flat) = (Show::Mask(uid), None, true)
                }
                Act::AddImage => {
                    // A layer with no mask covers nothing, so none is added when the dialog is closed.
                    if let Some(p) = pick() {
                        let uid = self.add_image_layer();
                        self.fill(Place::Mask(uid), p, ui.ctx());
                    }
                }
                Act::ChooseMask(uid) => {
                    if let Some(p) = pick() {
                        self.fill(Place::Mask(uid), p, ui.ctx());
                    }
                }
                Act::Remove(uid) => self.remove_layer(uid),
                Act::Move(from, to) => self.move_layer(from, to),
            }
        }
        let open_files: Vec<PathBuf> = if self.review.is_some() {
            [self.open_files(), self.elsewhere.clone()].concat()
        } else {
            Vec::new()
        };
        save::poll_dialog(ui.ctx(), &mut self.review, &mut self.saving, || open_files);
        // Up again, or never changed: the full map follows as it does after a slider.
        self.colour_held &= ui.input(|i| i.pointer.any_down());
        self.dragging |= self.colour_held;
        let key = self.key();
        let pending =
            self.albedo.is_some() && !self.waits_for_normal() && self.sent.as_ref() != Some(&key);
        if settle::due(ui, &mut self.settle, pending, &key) {
            self.submit(self.dragging);
        } else if pending {
            // Only a job still running: a finished one's result is on screen, and stays right if the value comes back.
            if let (true, Some(c)) = (self.running, self.cancel.take()) {
                // The running job is for older settings, and its result would land in the middle of the drag. With
                // `sent` empty a job follows even when the slider comes back to the value that job had.
                c.store(true, Ordering::Relaxed);
                self.sent = None;
                // The thread may be past its last cancel check and still answer: no reply has this id.
                self.jobs_sent += 1;
            }
        } else if self.last_draft && !self.dragging {
            self.submit(false);
        }
        if self.running {
            ui.ctx().request_repaint_after_secs(0.1);
        }
    }

    fn source_rows(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        if ui.button(OPEN_ALBEDO).clicked() {
            if let Some(p) = pick() {
                self.open_albedo(p, ui.ctx());
            }
        }
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Opening…");
            });
        }
        let Some((s, img)) = &self.albedo else {
            line(ui, EMPTY);
            // With no albedo there is no Save area, so a refusal or a failed read shows here.
            if let Some(Err(e)) = &self.status {
                error_line(ui, e);
            }
            return;
        };
        ui.add(egui::Label::new(egui::RichText::new(file_name(&s.path)).strong()).truncate())
            .on_hover_text(s.path.display().to_string());
        let (w, h) = (img.width, img.height);
        let (ow, oh) = out_size((w, h), MAX_SIZE);
        if (ow, oh) == (w, h) {
            line(ui, &format!("{w} × {h}"));
        } else {
            line(ui, &format!("{w} × {h}, made at {ow} × {oh}"));
        }
        // A first map at 4096 takes seconds; later jobs leave the old map on screen while they run.
        if self.running && self.outputs.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(WORKING);
            });
        }
    }

    fn normal_rows(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.add_space(8.0);
        ui.label("Normal");
        match layers::slot_row(
            ui,
            self.normal.as_ref().map(|(s, _)| s),
            "No normal",
            "Choose normal",
            Some("Clear normal"),
        ) {
            Some(SlotPress::Choose) => acts.push(Act::ChooseNormal),
            Some(SlotPress::Clear) => acts.push(Act::ClearNormal),
            None => {}
        }
        // What the map on screen was made with; a new normal's report comes with its map.
        let report = self
            .outputs
            .as_ref()
            .and_then(|o| o.prepared.report.clone());
        if let (Some((_, n)), Some((_, a))) = (&self.normal, &self.albedo) {
            if let Some(r) = &report {
                let green = if r.green == Green::Opengl {
                    "OpenGL"
                } else {
                    "DirectX"
                };
                line(
                    ui,
                    &match (r.green_guessed, r.green_sure) {
                        (false, _) => format!("Green: {green}"),
                        (true, true) => format!("Green: {green} (guessed)"),
                        (true, false) => format!("Green: undetermined, using {green}"),
                    },
                );
            }
            let name = |g: Option<Green>| match g {
                None => "Guess",
                Some(Green::Directx) => "DirectX",
                Some(Green::Opengl) => "OpenGL",
            };
            ui.horizontal(|ui| {
                egui::ComboBox::from_label("Normal's green")
                    .selected_text(name(self.green))
                    .show_ui(ui, |ui| {
                        for g in [None, Some(Green::Directx), Some(Green::Opengl)] {
                            ui.selectable_value(&mut self.green, g, name(g));
                        }
                    });
                hint(ui, "Normal's green", HELP_GREEN_IN);
            });
            let shape = |i: &Rgba32F| f64::from(i.width) / f64::from(i.height.max(1));
            if (shape(n) / shape(a) - 1.0).abs() > 0.01 {
                warn(ui, STRETCHED);
            }
        }
        ui.add_space(4.0);
        let tiling = |e: Edges| {
            if e == Edges::Repeats {
                "Repeats"
            } else {
                "Does not repeat"
            }
        };
        ui.horizontal(|ui| {
            egui::ComboBox::from_label("Tiling")
                .selected_text(tiling(self.edges))
                .show_ui(ui, |ui| {
                    for e in [Edges::Repeats, Edges::DoesNotRepeat] {
                        ui.selectable_value(&mut self.edges, e, tiling(e));
                    }
                });
            hint(ui, "Tiling", HELP_TILING);
        });
        if report.is_some_and(|r| r.seam_hint) {
            warn(ui, SEAM_HINT);
        }
    }

    /// One layer's block: its header and every setting it has. Returns where it was drawn.
    fn layer_rows(&mut self, ui: &mut egui::Ui, i: usize, acts: &mut Vec<Act>) -> egui::Rect {
        let no_normal = self.normal.is_none();
        // A signal the map on screen found nothing in. Without a normal the shape signals are off before any map.
        let flat = self.outputs.as_ref().map_or([false; 5], |o| o.flat);
        let off = |k: usize| flat[k] || (no_normal && k >= 2);
        let count = self.layers.len();
        let l = &mut self.layers[i];
        let (n, uid) = (i + 1, l.uid);
        let mut dragging = false;
        let mut colour_moved = false;
        // Keyed by the uid, so a slider keeps its state when its layer moves.
        let block = ui.push_id(uid, |ui| {
            ui.add_space(6.0);
            ui.separator();
            let title = match l.set.mask {
                Mask::Whole => "Whole texture",
                Mask::Colour { .. } => "Colour",
                Mask::Image { .. } => "Mask image",
            };
            match layers::header(
                ui,
                "rough-drag-layer",
                uid,
                n,
                title,
                i + 1 < count,
                i > 0,
                i + 2 < count,
            ) {
                Some(HeaderPress::Up) => acts.push(Act::Move(i, i - 1)),
                Some(HeaderPress::Down) => acts.push(Act::Move(i, i + 1)),
                Some(HeaderPress::Remove) => acts.push(Act::Remove(uid)),
                None => {}
            }
            match &mut l.set.mask {
                Mask::Whole => {}
                Mask::Colour {
                    rgb,
                    tolerance,
                    softness,
                } => {
                    ui.horizontal(|ui| {
                        // The stored colour is sRGB 0 to 1. Written back only on a change, so a colour picked from
                        // the 2D view is not rounded to 8 bits by being shown.
                        let mut bytes = rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                        let what = format!("Colour of layer {n}");
                        let b = ui.color_edit_button_srgb(&mut bytes).on_hover_text(&what);
                        b.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::ColorButton, true, &what)
                        });
                        if b.changed() {
                            *rgb = bytes.map(|v| f32::from(v) / 255.0);
                            colour_moved = true;
                        }
                        ui.label("Colour");
                    });
                    ui.horizontal(|ui| {
                        if layers::named_button(
                            ui,
                            "Pick from the 2D view",
                            &format!("Pick colour for layer {n} from the 2D view"),
                            true,
                        ) {
                            acts.push(Act::Pick(uid));
                        }
                        if layers::named_button(
                            ui,
                            "Show mask",
                            &format!("Show mask of layer {n}"),
                            true,
                        ) {
                            acts.push(Act::ShowMask(uid));
                        }
                    });
                    dragging |= slider_row_named(
                        ui,
                        &row("Tolerance", 0.0..=50.0, 10.0, HELP_TOLERANCE, 1),
                        tolerance,
                        &format!("Layer {n} tolerance"),
                    )
                    .dragging;
                    dragging |= slider_row_named(
                        ui,
                        &row("Softness", 0.0..=50.0, 10.0, HELP_SOFTNESS, 1),
                        softness,
                        &format!("Layer {n} softness"),
                    )
                    .dragging;
                }
                Mask::Image { invert, metal } => {
                    let file = l.plane.as_ref().map(|p| &p.source);
                    if layers::slot_row(
                        ui,
                        file,
                        "No mask",
                        &format!("Choose mask for layer {n}"),
                        None,
                    )
                    .is_some()
                    {
                        acts.push(Act::ChooseMask(uid));
                    }
                    ui.horizontal(|ui| {
                        let what = format!("Invert mask of layer {n}");
                        layers::named_checkbox(ui, invert, "Invert", &what);
                        hint(ui, &what, HELP_INVERT);
                    });
                    ui.horizontal(|ui| {
                        let what = format!("Show layer {n} as metal in the preview");
                        layers::named_checkbox(ui, metal, "Metal in the preview", &what);
                        hint(ui, &what, HELP_METAL);
                    });
                    if layers::named_button(
                        ui,
                        "Show mask",
                        &format!("Show mask of layer {n}"),
                        true,
                    ) {
                        acts.push(Act::ShowMask(uid));
                    }
                }
            }
            dragging |= slider_row_named(
                ui,
                &row("Base", 0.0..=1.0, 0.6, HELP_BASE, 2),
                &mut l.set.base,
                &format!("Layer {n} base"),
            )
            .dragging;
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let what = format!("{PRESET}, layer {n}");
                let b = ui.button(PRESET).on_hover_text(HELP_PRESET);
                b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &what));
                if b.clicked() {
                    acts.push(Act::Preset(uid));
                }
                hint(ui, &format!("Layer {n} preset"), HELP_PRESET);
            });
            for (k, (name, help)) in AMOUNTS.into_iter().enumerate() {
                let named = format!("Layer {n} {}", name.to_lowercase());
                let v = amount(&mut l.set.amounts, k);
                let moved = ui
                    .add_enabled_ui(!off(k), |ui| {
                        slider_row_named(ui, &row(name, -1.0..=1.0, 0.0, help, 2), v, &named)
                    })
                    .inner;
                dragging |= moved.dragging;
            }
            if no_normal {
                faint(ui, NEEDS_NORMAL);
            }
            let shape_stale = !no_normal
                && self
                    .outputs
                    .as_ref()
                    .is_some_and(|o| o.prepared.report.is_none());
            let named: Vec<&str> = (0..5)
                .filter(|&k| flat[k] && !((no_normal || shape_stale) && k >= 2))
                .map(|k| AMOUNTS[k].0)
                .collect();
            if !named.is_empty() {
                faint(ui, &format!("{NO_RANGE} {}.", named.join(", ")));
            }
        });
        self.dragging |= dragging;
        // Held in the picker: the mask follows as drafts until the pointer is up (`draw_column` ends it).
        self.colour_held |= colour_moved;
        block.response.rect
    }

    fn whole_rows(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.separator();
        ui.label(egui::RichText::new("Whole map").strong());
        let mut dragging = slider_row_named(
            ui,
            &row("Soften (texels at 1K)", 0.0..=8.0, 0.0, HELP_SOFTEN, 1),
            &mut self.soften,
            "Soften",
        )
        .dragging;
        dragging |= slider_row_named(
            ui,
            &row("Lowest", 0.0..=1.0, 0.0, HELP_LOWEST, 2),
            &mut self.lowest,
            "Lowest",
        )
        .dragging;
        dragging |= slider_row_named(
            ui,
            &row("Highest", 0.0..=1.0, 1.0, HELP_HIGHEST, 2),
            &mut self.highest,
            "Highest",
        )
        .dragging;
        self.dragging |= dragging;
        if let Some(o) = &self.outputs {
            ui.add_space(6.0);
            line(
                ui,
                &format!(
                    "Mean {:.2}. 90 % of the map is between {:.2} and {:.2}.",
                    o.mean, o.p05, o.p95
                ),
            );
        }
    }

    /// True once after a press that needs the 2D view (a pick started, Show mask): the app switches to 2D.
    pub fn take_flat(&mut self) -> bool {
        std::mem::take(&mut self.want_flat)
    }

    /// The 2D view: a "Map" combo, "Repeat 2x2", and the image fitted and centred. Applies a pick.
    pub fn draw_centre(&mut self, ui: &mut egui::Ui) {
        let Some((_, albedo)) = self.albedo.clone() else {
            return;
        };
        // The layers that have a mask, with their place in the list: the bottom layer covers everything.
        let masked: Vec<(u64, usize, bool)> = self
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.set.mask != Mask::Whole)
            .map(|(i, l)| (l.uid, i + 1, matches!(l.set.mask, Mask::Colour { .. })))
            .collect();
        let place = |uid: u64| masked.iter().find(|m| m.0 == uid).map(|m| m.1);
        // A layer that is gone has no mask to show and no colour to pick.
        if matches!(self.show, Show::Mask(uid) if place(uid).is_none()) {
            self.show = Show::Roughness;
        }
        self.picking = self
            .picking
            .filter(|&uid| masked.iter().any(|m| m.0 == uid && m.2));
        let name = |s: Show| match s {
            Show::Roughness => "Roughness".to_string(),
            Show::Albedo => "Albedo".to_string(),
            Show::Mask(uid) => format!("Mask of layer {}", place(uid).unwrap_or(0)),
        };
        ui.horizontal(|ui| {
            // A pick shows the albedo whatever is chosen here.
            ui.add_enabled_ui(self.picking.is_none(), |ui| {
                egui::ComboBox::from_label("Map")
                    .selected_text(name(self.show))
                    .show_ui(ui, |ui| {
                        for s in [Show::Roughness, Show::Albedo]
                            .into_iter()
                            .chain(masked.iter().map(|m| Show::Mask(m.0)))
                        {
                            ui.selectable_value(&mut self.show, s, name(s));
                        }
                    });
            });
            ui.checkbox(&mut self.repeat, "Repeat 2x2");
        });
        let mut shown = self.show;
        if let Some(n) = self.picking.and_then(place) {
            shown = Show::Albedo;
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Click the albedo to pick the colour for layer {n}."
                ));
                if ui.button("Cancel").clicked() {
                    self.picking = None;
                }
            });
        }
        let linear = egui::TextureOptions::LINEAR;
        let tex = if shown == Show::Albedo {
            let make = || {
                ui.ctx().load_texture(
                    "rough-albedo",
                    view2d::rgb_image((albedo.width, albedo.height), &albedo.px),
                    linear,
                )
            };
            Some(self.tex_albedo.get_or_insert_with(make).clone())
        } else {
            // The newest output's map or mask. A mask that output does not hold yet (its layer is new) waits.
            let key = self.outputs.as_ref().map(|o| (shown, o.id));
            if let (Some(o), true) = (&self.outputs, self.tex_map.as_ref().map(|(k, _)| *k) != key)
            {
                let image = match shown {
                    Show::Mask(uid) => {
                        let mask = o
                            .masks
                            .iter()
                            .find(|(u, _)| *u == uid)
                            .and_then(|(_, m)| m.as_ref());
                        mask.map(|m| view::gray_image((o.rough.width, o.rough.height), m))
                    }
                    _ => Some(view2d::gray_image(&o.rough)),
                };
                self.tex_map =
                    image.map(|i| ((shown, o.id), ui.ctx().load_texture("rough-map", i, linear)));
            }
            self.tex_map
                .as_ref()
                .filter(|(k, _)| Some(*k) == key)
                .map(|(_, t)| t.clone())
        };
        let Some(tex) = tex else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(WORKING);
            });
            return;
        };
        let hit = view::copies(
            ui,
            (albedo.width, albedo.height),
            self.repeat,
            &tex,
            &name(shown),
            self.picking.is_some(),
        );
        if let (Some(uid), Some(uv)) = (self.picking, hit) {
            if let Some(Mask::Colour { rgb, .. }) = self
                .layers
                .iter_mut()
                .find(|l| l.uid == uid)
                .map(|l| &mut l.set.mask)
            {
                *rgb = files::pick_colour(&albedo, uv);
            }
            // The mask it gives is the answer to the click.
            (self.picking, self.show) = (None, Show::Mask(uid));
        }
    }

    fn albedo_path(&self) -> Option<&Path> {
        self.albedo.as_ref().map(|(s, _)| s.path.as_path())
    }

    /// The files this tab has open: the albedo first, then the normal, every layer's mask, and those being read.
    pub fn open_files(&self) -> Vec<PathBuf> {
        self.open_file_paths().map(Path::to_path_buf).collect()
    }

    /// Borrows every open file path without allocating.
    pub fn open_file_paths(&self) -> impl Iterator<Item = &Path> + Clone {
        let normal = self.normal.as_ref().map(|(s, _)| s.path.as_path());
        let masks = self
            .layers
            .iter()
            .filter_map(|l| l.plane.as_ref().map(|p| p.source.path.as_path()));
        let open = self
            .albedo
            .as_ref()
            .map(|(s, _)| s.path.as_path())
            .into_iter()
            .chain(normal)
            .chain(masks);
        open.chain(self.loads.iter().map(|(_, _, p, _)| p.as_path()))
    }

    /// The output's file name in the save folder: the first numbered name that is no file open in Texalith.
    fn save_name(&self) -> Option<String> {
        let (a, f) = (self.albedo_path()?, self.folder.as_ref()?);
        let taken: Vec<&Path> = self
            .open_file_paths()
            .chain(self.elsewhere.iter().map(PathBuf::as_path))
            .collect();
        Some(free_name(f, &files::out_name(&files::base(a)), &taken))
    }

    fn save_rows(&mut self, ui: &mut egui::Ui) {
        folder_row(ui, &mut self.folder);
        let has_name =
            if let (Some((albedo, _)), Some(f)) = (self.albedo.as_ref(), self.folder.as_ref()) {
                let a = albedo.path.as_path();
                let normal = self.normal.as_ref().map(|(s, _)| s.path.as_path());
                let masks = self
                    .layers
                    .iter()
                    .filter_map(|l| l.plane.as_ref().map(|p| p.source.path.as_path()));
                let open = std::iter::once(a)
                    .chain(normal)
                    .chain(masks)
                    .chain(self.loads.iter().map(|(_, _, p, _)| p.as_path()));
                let taken = open.chain(self.elsewhere.iter().map(PathBuf::as_path));
                self.name_cache
                    .get(f, a, false, taken, || files::out_name(&files::base(a)));
                true
            } else {
                false
            };
        // The newest job's full map: a draft is smaller than the file would be.
        let ready = self
            .outputs
            .as_ref()
            .is_some_and(|o| o.id == self.jobs_sent && !o.draft)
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
        let (Some((albedo, _)), Some(out), Some(f), Some(name)) =
            (&self.albedo, &self.outputs, &self.folder, self.save_name())
        else {
            return;
        };
        let (albedo, out, path) = (albedo.clone(), out.clone(), f.join(&name));
        let normal = self.normal.as_ref().map(|(s, _)| s.clone());
        // By uid, not by the column's order: the recipe recorded is the one that was mixed.
        let of = |uid: u64| {
            self.layers
                .iter()
                .find(|l| l.uid == uid)
                .and_then(|l| l.plane.as_ref())
                .map(|p| p.source.clone())
        };
        let planes: Vec<Option<Source>> = out.masks.iter().map(|(uid, _)| of(*uid)).collect();
        let sources = [self.open_files(), self.elsewhere.clone()].concat();
        self.status = None;
        self.saving = Some(save::start(
            ctx,
            sources,
            save::says_one(f.clone(), name),
            move || {
                let planes: Vec<Option<&Source>> = planes.iter().map(Option::as_ref).collect();
                let recipe = settings_json(&out.settings, &out.prepared, normal.as_ref(), &planes);
                vec![(
                    MapKind::Roughness,
                    Planned {
                        path,
                        bytes: rough_png(&out.rough, &albedo, recipe),
                    },
                )]
            },
        ));
    }
}
