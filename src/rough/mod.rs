//! Roughness from an albedo, an optional normal and a list of layers (spec:
//! `docs/superpowers/specs/2026-11-12-roughness-layers-design.md`). A layer is a mask, a base value and five signed
//! amounts: `value = base + SCALE × Σ amount × signal`.
pub mod files;
pub mod mask;
pub mod mix;
pub mod signals;
pub mod tab;
#[cfg(test)]
pub(crate) mod testkit;
pub mod view;
pub mod worker;

/// How far an amount of 1 moves a texel at the signal's 95th percentile.
pub const SCALE: f32 = 0.25;

/// The five signed amounts of a layer, each -1 to +1. The field order is the signal order.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Amounts {
    pub brightness: f32,
    pub fine_detail: f32,
    pub height: f32,
    pub edges: f32,
    pub crevices: f32,
}

impl Amounts {
    pub fn array(&self) -> [f32; 5] {
        [
            self.brightness,
            self.fine_detail,
            self.height,
            self.edges,
            self.crevices,
        ]
    }
}

/// "Dark and recessed is rougher": one fit over every second set of the owner's Skyrim PBR sets
/// (`research_notes/Roughness generation/skyrim_study.md`, "The design's exact setup").
pub const DARK_RECESSED: Amounts = Amounts {
    brightness: -0.15,
    fine_detail: 0.0,
    height: 0.0,
    edges: -0.07,
    crevices: 0.07,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Mask {
    Whole,
    /// `rgb` is a stored sRGB colour, 0 to 1. Tolerance and softness are Lab distances, 0 to 50.
    Colour {
        rgb: [f32; 3],
        tolerance: f32,
        softness: f32,
    },
    /// A grey file. `metal`: the 3D preview binds it as metal.
    Image {
        invert: bool,
        metal: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub mask: Mask,
    pub base: f32,
    pub amounts: Amounts,
}

/// `layers[0]` is the top. The last layer is the bottom and its mask is `Whole`.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub layers: Vec<Layer>,
    /// A blur of the finished map, in texels at a width of 1024.
    pub soften: f32,
    pub lowest: f32,
    pub highest: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            layers: vec![Layer {
                mask: Mask::Whole,
                base: 0.6,
                amounts: Amounts::default(),
            }],
            soften: 0.0,
            lowest: 0.0,
            highest: 1.0,
        }
    }
}

/// `albedo` halved (both sides, rounding down, at least 1) until the longer side is `max_long` or less.
pub fn out_size(albedo: (u32, u32), max_long: u32) -> (u32, u32) {
    let (mut w, mut h) = albedo;
    while w.max(h) > max_long {
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_recipe_is_one_flat_layer() {
        let s = Settings::default();
        assert_eq!(
            s.layers,
            vec![Layer {
                mask: Mask::Whole,
                base: 0.6,
                amounts: Amounts::default()
            }]
        );
        assert_eq!((s.soften, s.lowest, s.highest), (0.0, 0.0, 1.0));
    }

    #[test]
    fn the_preset_is_the_fitted_one() {
        assert_eq!(DARK_RECESSED.array(), [-0.15, 0.0, 0.0, -0.07, 0.07]);
    }

    #[test]
    fn the_output_is_the_albedo_halved_to_fit() {
        assert_eq!(out_size((1000, 600), 4096), (1000, 600));
        assert_eq!(out_size((8192, 4096), 4096), (4096, 2048));
        assert_eq!(out_size((5000, 3), 4096), (2500, 1));
        assert_eq!(out_size((4096, 4096), 1024), (1024, 1024));
    }
}
