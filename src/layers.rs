//! The widgets of a layer list, shared by the RNM and Roughness tabs: a layer's header row, a file row, drag and
//! drop to reorder, and the named button and checkbox the tests find by name.
use crate::export::file_name;
use crate::from_normal::files::Source;
use eframe::egui;
use std::path::Path;

pub const HANDLE: &str = "☰";
pub const UP: &str = "⏶";
pub const DOWN: &str = "⏷";
pub const REMOVE: &str = "🗙";
/// Every symbol a layer list draws as text. The bundled fonts lack many symbols, and a missing one draws as an empty
/// box, so a test checks the font has each of these.
pub const GLYPHS: [&str; 4] = [HANDLE, UP, DOWN, REMOVE];

/// `f`, with a panic turned into an `Err` that names the file, so a reader bug is reported instead of dropped.
pub(crate) fn guarded<T>(path: &Path, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(format!(
            "Could not read {}: the image reader stopped on it.",
            file_name(path)
        ))
    })
}

/// The insert place, 0 to `centres.len()`, for a pointer at height `y`: the number of blocks whose centre is above it.
pub fn drop_slot(centres: &[f32], y: f32) -> usize {
    centres.iter().filter(|&&c| c < y).count()
}

/// Where the layer at `from` ends up when it is dropped at insert place `slot`.
pub fn drop_index(from: usize, slot: usize) -> usize {
    if slot > from {
        slot - 1
    } else {
        slot
    }
}

/// A button that shows `text` and is named `what`.
pub(crate) fn named_button(ui: &mut egui::Ui, text: &str, what: &str, on: bool) -> bool {
    let b = ui
        .add_enabled(on, egui::Button::new(text))
        .on_hover_text(what);
    b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, on, what));
    b.clicked()
}

/// A checkbox that shows `text` and is named `what`.
pub(crate) fn named_checkbox(ui: &mut egui::Ui, v: &mut bool, text: &str, what: &str) {
    let c = ui.checkbox(v, text);
    let on = *v;
    c.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, what));
}

pub(crate) enum SlotPress {
    Choose,
    Clear,
}

/// The file name (full path on hover) or `empty`, then "Choose…" named `choose` and, when `clear` names one, a
/// clear button that is on while there is a file.
pub(crate) fn slot_row(
    ui: &mut egui::Ui,
    file: Option<&Source>,
    empty: &str,
    choose: &str,
    clear: Option<&str>,
) -> Option<SlotPress> {
    let mut press = None;
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| match file {
            Some(s) => {
                ui.add(egui::Label::new(file_name(&s.path)).truncate())
                    .on_hover_text(s.path.display().to_string());
            }
            None => {
                ui.weak(empty);
            }
        },
        |ui| {
            if let Some(clear) = clear {
                if named_button(ui, REMOVE, clear, file.is_some()) {
                    press = Some(SlotPress::Clear);
                }
            }
            if named_button(ui, "Choose…", choose, true) {
                press = Some(SlotPress::Choose);
            }
        },
    );
    press
}

/// What a dragged layer header carries: the layer's uid.
struct DragLayer(u64);

pub(crate) enum HeaderPress {
    Up,
    Down,
    Remove,
}

/// One layer's header. `n` is its place, 1 for the top; `title` is shown as "Layer {n}: {title}". With `movable`
/// false the row is the title alone: no handle, no buttons. `salt` keeps two tabs' drag ids apart.
#[allow(clippy::too_many_arguments)]
pub(crate) fn header(
    ui: &mut egui::Ui,
    salt: &'static str,
    uid: u64,
    n: usize,
    title: &str,
    movable: bool,
    can_up: bool,
    can_down: bool,
) -> Option<HeaderPress> {
    let text = egui::RichText::new(format!("Layer {n}: {title}")).strong();
    if !movable {
        ui.add(egui::Label::new(text).selectable(false).truncate());
        return None;
    }
    let mut press = None;
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            // Not selectable, so a press on the title starts the drag and not a text selection.
            let drag = ui.dnd_drag_source(egui::Id::new((salt, uid)), DragLayer(uid), |ui| {
                ui.add(egui::Label::new(HANDLE).selectable(false));
                ui.add(egui::Label::new(text).selectable(false));
            });
            let what = format!("Drag layer {n}");
            drag.response
                .on_hover_text("Drag to reorder")
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, &what));
        },
        |ui| {
            if named_button(ui, REMOVE, &format!("Remove layer {n}"), true) {
                press = Some(HeaderPress::Remove);
            }
            if named_button(ui, DOWN, &format!("Move layer {n} down"), can_down) {
                press = Some(HeaderPress::Down);
            }
            if named_button(ui, UP, &format!("Move layer {n} up"), can_up) {
                press = Some(HeaderPress::Up);
            }
        },
    );
    press
}

/// The drag of a layer over its list: where it would land, kept between frames.
#[derive(Default)]
pub(crate) struct Reorder {
    /// While a layer is dragged over the list: the insert place under the pointer.
    drop_at: Option<usize>,
}

impl Reorder {
    /// Call once a frame after the blocks are drawn. `uids` and `blocks` are the movable layers, top first. The drop
    /// area runs from the first block's top to `end`. On a release over it: the dragged layer's index and the index
    /// it goes to. While dragging it paints the insert line.
    pub(crate) fn rows(
        &mut self,
        ui: &egui::Ui,
        uids: &[u64],
        blocks: &[egui::Rect],
        end: f32,
    ) -> Option<(usize, usize)> {
        let dragged = egui::DragAndDrop::payload::<DragLayer>(ui.ctx()).map(|d| d.0);
        let (Some(uid), Some(first), Some(last)) = (dragged, blocks.first(), blocks.last()) else {
            self.drop_at = None;
            return None;
        };
        // Only the visible part of the list takes a drop, so a release over the Save area below a long list is none.
        let area = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), first.top()..=end)
            .intersect(ui.clip_rect());
        // With no pointer position (it left the window on this frame) the place from the frame before stands.
        if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            let centres: Vec<f32> = blocks.iter().map(|b| b.center().y).collect();
            self.drop_at = area.contains(p).then(|| drop_slot(&centres, p.y));
        }
        if ui.input(|i| i.pointer.primary_released()) {
            // egui drops the payload at the end of this frame.
            let from = uids.iter().position(|&u| u == uid);
            let slot = self.drop_at.take();
            return from
                .zip(slot)
                .map(|(from, slot)| (from, drop_index(from, slot)));
        }
        if let Some(slot) = self.drop_at {
            let y = blocks.get(slot).map_or(last.bottom(), |b| b.top());
            ui.painter().hline(
                area.x_range(),
                y,
                egui::Stroke::new(2.0, ui.visuals().selection.bg_fill),
            );
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panicking_reader_is_reported_by_file_name() {
        let r: Result<(), String> = guarded(Path::new("C:/t/rock_n.png"), || panic!("decoder bug"));
        assert_eq!(
            r,
            Err("Could not read rock_n.png: the image reader stopped on it.".into())
        );
        assert_eq!(
            guarded(Path::new("C:/t/rock_n.png"), || Ok::<_, String>(7)),
            Ok(7)
        );
    }

    #[test]
    fn the_drop_slot_counts_the_blocks_above_the_pointer() {
        let c = [100.0, 200.0, 300.0];
        assert_eq!(
            [50.0, 150.0, 250.0, 999.0].map(|y| drop_slot(&c, y)),
            [0, 1, 2, 3]
        );
        assert_eq!(drop_slot(&[], 5.0), 0);
    }

    #[test]
    fn a_drop_beside_itself_keeps_the_place() {
        assert_eq!((drop_index(1, 1), drop_index(1, 2)), (1, 1));
        assert_eq!((drop_index(0, 3), drop_index(2, 0)), (2, 0));
    }
}
