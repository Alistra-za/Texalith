//! The Roughness tab's 2D view: which image it shows, and where a click on it lands.
use eframe::egui;

/// What the 2D view shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Roughness,
    Albedo,
    /// The mask of the layer with this uid.
    Mask(u64),
}

/// Where `pos` lands in an image drawn in `whole` as `n` x `n` copies: across and down, 0 to 1 within one copy.
/// `None` outside `whole`.
pub fn uv_at(whole: egui::Rect, n: usize, pos: egui::Pos2) -> Option<[f32; 2]> {
    if !whole.contains(pos) || whole.width() <= 0.0 || whole.height() <= 0.0 {
        return None;
    }
    let t = (pos - whole.min) / whole.size() * n as f32;
    Some([t.x.fract(), t.y.fract()])
}

/// A grey image of `px` (0 to 1), `size` texels.
pub(crate) fn gray_image(size: (u32, u32), px: &[f32]) -> egui::ColorImage {
    let bytes: Vec<u8> = px
        .iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect();
    egui::ColorImage::from_gray([size.0 as usize, size.1 as usize], &bytes)
}

/// Draws `tex` fitted and centred in what is left of `ui`, once or as 2 x 2 copies, each named `name`; `size` gives
/// the shape. The copies are laid out as `view2d::draw` lays them out. Returns where in the image a click landed.
pub(crate) fn copies(
    ui: &mut egui::Ui,
    size: (u32, u32),
    repeat: bool,
    tex: &egui::TextureHandle,
    name: &str,
    picking: bool,
) -> Option<[f32; 2]> {
    let n = if repeat { 2 } else { 1 };
    let area = ui.available_rect_before_wrap();
    let (w, h) = (
        size.0.max(1) as f32 * n as f32,
        size.1.max(1) as f32 * n as f32,
    );
    let scale = (area.width() / w).min(area.height() / h);
    let whole = egui::Rect::from_center_size(area.center(), egui::vec2(w, h) * scale);
    let cell = whole.size() / n as f32;
    let mut hit = None;
    for i in 0..n * n {
        let min = whole.min + egui::vec2((i % n) as f32 * cell.x, (i / n) as f32 * cell.y);
        let rect = egui::Rect::from_min_size(min, cell);
        let mut r = ui.allocate_rect(rect, egui::Sense::click());
        egui::Image::new(tex).paint_at(ui, rect);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, name));
        if picking {
            r = r.on_hover_cursor(egui::CursorIcon::Crosshair);
        }
        if r.clicked() {
            hit = r.interact_pointer_pos().and_then(|p| uv_at(whole, n, p));
        }
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_lands_in_its_copy() {
        let whole = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(200.0, 100.0));
        assert_eq!(uv_at(whole, 1, egui::pos2(150.0, 75.0)), Some([0.25, 0.25]));
        // Repeat 2x2: each copy is 100 x 50. A click in the right-hand, lower copy reads as that copy's own place.
        assert_eq!(
            uv_at(whole, 2, egui::pos2(225.0, 137.5)),
            Some([0.25, 0.75])
        );
        assert_eq!(uv_at(whole, 2, egui::pos2(99.0, 75.0)), None);
        // An area with no size has no place in it.
        assert_eq!(
            uv_at(
                egui::Rect::from_min_size(egui::pos2(5.0, 5.0), egui::Vec2::ZERO),
                1,
                egui::pos2(5.0, 5.0)
            ),
            None
        );
    }
}
