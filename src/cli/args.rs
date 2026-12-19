//! `clap` argument definitions for `texalith` CLI subcommands.
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "texalith",
    version,
    about = "Texalith — Skyrim texture map generator (GUI when launched with no arguments)"
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Make Parallax, AO, Curvature, Cavity, Height data (and Normal from height) maps.
    Material(MaterialArgs),
    /// Blend Bump, Detail and Bent layers into a base tangent-space normal map.
    Rnm(RnmArgs),
    /// Convert a panorama, cross, strip, mirror ball, angular map, photo or six face files into a 6:1 `_e.png` strip.
    Cubemap(CubemapArgs),
    /// Make a roughness map from an albedo and optional normal map.
    Roughness(RoughnessArgs),
    /// Inspect image dimensions and Texalith provenance markers.
    Inspect(InspectArgs),
}

#[derive(Args, Clone, Debug)]
pub struct WriteArgs {
    /// Output folder (defaults to the input file's folder).
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// Allow overwriting files not made (or edited) by Texalith. Open inputs are still never overwritten.
    #[arg(long)]
    pub overwrite: bool,
    /// Skip backing up overwritten foreign files into `_sdc/texalith-backup`.
    #[arg(long)]
    pub no_backup: bool,
    /// Compute and report what would be written or kept without writing to disk.
    #[arg(long)]
    pub dry_run: bool,
    /// Emit machine-readable JSON on stdout (human messages go to stderr).
    #[arg(long)]
    pub json: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum EdgesArg {
    Repeats,
    NoRepeat,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum GreenOutArg {
    Dx,
    Gl,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum GreenInArg {
    Guess,
    Dx,
    Gl,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum FlatArg {
    MidGrey,
    White,
}

#[derive(Args, Debug)]
pub struct MaterialArgs {
    /// Input normal or height map.
    pub input: PathBuf,
    /// Comma-separated maps to save: parallax,ao,curvature,cavity,height,normal.
    #[arg(long)]
    pub maps: Option<String>,
    /// Output longer side (power of two, up to source size and 4096).
    #[arg(long)]
    pub size: Option<u32>,
    #[arg(long, value_enum, default_value_t = EdgesArg::Repeats)]
    pub edges: EdgesArg,
    /// Flatten broad shapes, 0 to 1.
    #[arg(long)]
    pub flatten: Option<f32>,
    /// Parallax depth, 0.01 to 1.0.
    #[arg(long)]
    pub depth: Option<f32>,
    /// Set parallax depth to match the normal's implied relief.
    #[arg(long)]
    pub match_normal: bool,
    #[arg(long, value_enum, default_value_t = FlatArg::MidGrey)]
    pub flat: FlatArg,
    /// Smooth sharp steps before parallax (sigma in texels, 0 to 8).
    #[arg(long)]
    pub smooth: Option<f32>,
    /// Invert parallax map.
    #[arg(long)]
    pub invert: bool,
    /// Height-to-normal depth (% of width, 0.05 to 5).
    #[arg(long)]
    pub normal_depth: Option<f32>,
    #[arg(long, value_enum, default_value_t = GreenOutArg::Dx)]
    pub green_out: GreenOutArg,
    #[arg(long, value_enum, default_value_t = GreenInArg::Guess)]
    pub green_in: GreenInArg,
    #[arg(long)]
    pub ao_reach: Option<f32>,
    #[arg(long)]
    pub ao_strength: Option<f32>,
    #[arg(long)]
    pub surface_depth: Option<f32>,
    #[arg(long)]
    pub line_thickness: Option<f32>,
    #[arg(long)]
    pub contrast: Option<f32>,
    #[arg(long)]
    pub crevice_width: Option<f32>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Args, Debug)]
pub struct RnmArgs {
    /// Base tangent-space normal map (`_n` or `_cnr`).
    pub base: PathBuf,
    /// Layer spec: `kind:path[:strength=F][:flip][:mask=PATH][:ao=PATH][:use-ao|:no-ao][:ao-power=F]`
    /// (for `bump`, `strength` is raw `k`, shown as `2k` texels in the desktop app).
    #[arg(long = "layer")]
    pub layers: Vec<String>,
    /// JSON array of layer specs (path to file or inline JSON). Ideal for Windows paths with colons.
    #[arg(long)]
    pub layers_json: Option<String>,
    /// Do not auto-discover sibling layer files beside the base.
    #[arg(long)]
    pub no_siblings: bool,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum SourceTypeArg {
    Panorama,
    VCross,
    HCross,
    HStrip,
    VStrip,
    MirrorBall,
    Angular,
    Photo,
    Faces,
}

#[derive(Args, Debug)]
pub struct CubemapArgs {
    /// Source image (or one of six face files).
    pub input: PathBuf,
    #[arg(long, value_enum)]
    pub source_type: Option<SourceTypeArg>,
    #[arg(long)]
    pub softness: Option<f32>,
    #[arg(long, allow_negative_numbers = true)]
    pub brightness: Option<f32>,
    /// Face edge in pixels (power of two, 4..=2048).
    #[arg(long)]
    pub side: Option<u32>,
    /// Degrees around the up axis, clockwise seen from above.
    #[arg(long, allow_negative_numbers = true)]
    pub yaw: Option<f32>,
    #[arg(long)]
    pub mirror: bool,
    #[arg(long)]
    pub rolloff: bool,
    #[arg(long)]
    pub white_point: Option<f32>,
    /// Colour strength, 0 to 2 (1 unchanged).
    #[arg(long)]
    pub saturation: Option<f32>,
    /// Tint colour as `R,G,B` (0..=255).
    #[arg(long)]
    pub tint: Option<String>,
    #[arg(long)]
    pub ground_fill: bool,
    /// Ground solid colour as `R,G,B` (0..=255). If omitted with `--ground-fill`, darkens toward the bottom.
    #[arg(long)]
    pub ground_colour: Option<String>,
    #[arg(long, allow_negative_numbers = true)]
    pub horizon: Option<f32>,
    /// Do not turn a vertical cross's bottom cell 180 degrees.
    #[arg(long)]
    pub no_turn_bottom: bool,
    /// Fix one face: `<posx|negx|posy|negy|posz|negz>:<0|90|180|270>[:none|lr|tb]`.
    #[arg(long = "fix-face")]
    pub fix_faces: Vec<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum PresetArg {
    DarkRecessed,
}

#[derive(Args, Debug)]
pub struct RoughnessArgs {
    /// Albedo (colour) map.
    pub albedo: PathBuf,
    /// Optional normal map (otherwise auto-discovers `<base>_n` beside the albedo).
    #[arg(long, conflicts_with = "no_normal")]
    pub normal: Option<PathBuf>,
    /// Skip auto-discovering `<base>_n` beside the albedo.
    #[arg(long)]
    pub no_normal: bool,
    #[arg(long, value_enum, default_value_t = EdgesArg::Repeats)]
    pub edges: EdgesArg,
    #[arg(long, value_enum, default_value_t = GreenInArg::Guess)]
    pub green_in: GreenInArg,
    /// Base roughness for the whole-texture layer, 0 to 1.
    #[arg(long)]
    pub base: Option<f32>,
    #[arg(long, allow_negative_numbers = true)]
    pub brightness: Option<f32>,
    #[arg(long, allow_negative_numbers = true)]
    pub fine_detail: Option<f32>,
    #[arg(long, allow_negative_numbers = true)]
    pub height: Option<f32>,
    #[arg(long, allow_negative_numbers = true)]
    pub edges_amount: Option<f32>,
    #[arg(long, allow_negative_numbers = true)]
    pub crevices: Option<f32>,
    #[arg(long, value_enum)]
    pub preset: Option<PresetArg>,
    /// JSON recipe array of layers (path to file or inline JSON).
    #[arg(
        long,
        conflicts_with_all = [
            "base",
            "brightness",
            "fine_detail",
            "height",
            "edges_amount",
            "crevices",
            "preset",
        ]
    )]
    pub layers_json: Option<String>,
    /// Blur of finished map in texels at 1K.
    #[arg(long)]
    pub soften: Option<f32>,
    #[arg(long)]
    pub lowest: Option<f32>,
    #[arg(long)]
    pub highest: Option<f32>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Args, Debug)]
pub struct InspectArgs {
    /// One or more image files to inspect.
    #[arg(required = true)]
    pub files: Vec<PathBuf>,
    /// Emit machine-readable JSON on stdout.
    #[arg(long)]
    pub json: bool,
}
