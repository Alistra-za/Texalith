//! The preview thread on the real renderer: its shaders, its picture, and its recovery from a lost device. Uses the GPU.
use eframe::egui;
use render3d::cs_settings::{defaults, preview_defines};
use render3d::scene::{AUTO_PITCH, AUTO_YAW};
use render3d::Builtin;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
#[path = "common/testmaps.rs"]
mod testmaps;
use texalith::preview::{spawn, Cmd, Content, Frame, Reply, View};

/// A Tessalith rev that compiles other features changes the look of every preview: compare frames and decide.
#[test]
fn the_preview_compiles_the_pinned_features() {
    assert_eq!(
        preview_defines(defaults(), true),
        [
            "CS_HAIR",
            "CS_SKIN",
            "DYNAMIC_CUBEMAPS",
            "ENABLE_LL",
            "EXTENDED_MATERIALS",
            "EXTENDED_TRANSLUCENCY",
            "VANILLA_FRESNEL"
        ]
    );
}

#[test]
fn licence_files_are_in_the_repo() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("LICENSES/community-shaders");
    for f in [
        "COPYING.txt",
        "EXCEPTIONS.md",
        "THIRD_PARTY.md",
        "LICENSE-Perapechka-MIT.txt",
        "LICENSE-SebH-MIT.txt",
        "Unlicense-optimized-ggx.txt",
    ] {
        assert!(dir.join(f).is_file(), "{f} is missing");
    }
}

/// `Renderer::new` leaves the frame in linear light: the thread turns the display encode on (`set_features_on`).
#[test]
fn the_frame_is_encoded_for_display() {
    let (tx, rx) = start("encoded");
    let mut recovered = 0;
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Sphere,
        displacement: 1.0,
        maps: Default::default(),
        white: false,
    }))
    .unwrap();
    tx.send(Cmd::Render(View {
        yaw: AUTO_YAW,
        pitch: AUTO_PITCH,
        zoom: 1.0,
        w: 800,
        h: 600,
    }))
    .unwrap();
    let f = next_frame(&rx, &mut recovered);
    let mut lit: Vec<u32> = f
        .image
        .pixels
        .iter()
        .map(|p| (u32::from(p.r()) + u32::from(p.g()) + u32::from(p.b())) / 3)
        .filter(|v| *v > 0)
        .collect();
    lit.sort_unstable();
    let median = lit[lit.len() / 2];
    println!("display-encoded sphere median: {median}");
    assert!(
        median > 185,
        "median of the lit texels is {median}: the frame is not encoded for display"
    );
}

/// A file where the cache folder should be: nothing can be made under it. The preview still draws (shaders are
/// compiled again each run), or says why it cannot.
#[test]
fn a_cache_folder_that_cannot_be_made_still_gets_an_answer() {
    let blocked = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache-blocked");
    let _ = std::fs::remove_dir_all(&blocked);
    std::fs::write(&blocked, b"in the way").unwrap();
    let (tx, rx) = spawn(blocked.join("shader-cache"), egui::Context::default());
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Sphere,
        displacement: 1.0,
        maps: Default::default(),
        white: false,
    }))
    .unwrap();
    tx.send(Cmd::Render(VIEW)).unwrap();
    loop {
        match rx
            .recv_timeout(Duration::from_secs(120))
            .expect("the thread must answer, not die")
        {
            Reply::Frame(_) => break,
            Reply::Failed(e) => {
                assert!(!e.is_empty());
                break;
            }
            _ => {}
        }
    }
}

fn next_frame(rx: &Receiver<Reply>, recovered: &mut u32) -> Frame {
    loop {
        match rx.recv_timeout(Duration::from_secs(120)).expect("a reply") {
            Reply::Frame(f) => return f,
            Reply::Failed(e) => panic!("{e}"),
            Reply::Recovered { .. } => *recovered += 1,
            Reply::Ready { .. } => {}
        }
    }
}

fn start(tmp: &str) -> (Sender<Cmd>, Receiver<Reply>) {
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join(tmp);
    std::fs::create_dir_all(&cache).unwrap();
    spawn(cache, egui::Context::default())
}

// 3.14 is the yaw the frames were pinned at, not a rounded pi.
#[allow(clippy::approx_constant)]
const VIEW: View = View {
    yaw: 3.14,
    pitch: 0.25,
    zoom: 1.0,
    w: 320,
    h: 240,
};

#[test]
fn a_lost_device_comes_back_with_the_same_picture_and_the_latest_maps() {
    let (tx, rx) = start("recovery");
    let mut recovered = 0;
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Sphere,
        ..testmaps::content(64)
    }))
    .unwrap();
    tx.send(Cmd::Render(VIEW)).unwrap();
    let before = next_frame(&rx, &mut recovered);

    tx.send(Cmd::LoseDevice).unwrap();
    let after = next_frame(&rx, &mut recovered);
    assert_eq!(recovered, 1);
    assert_eq!(
        before.image.pixels, after.image.pixels,
        "recovery changed the picture"
    );

    // A map swapped before the loss must survive it: the reload uses the kept bytes, not the original maps.
    let flat = testmaps::dds(1, &[[20, 200, 20, 255]], true);
    tx.send(Cmd::SwapMap("a", Arc::new(flat))).unwrap();
    let swapped = next_frame(&rx, &mut recovered);
    assert_ne!(
        before.image.pixels, swapped.image.pixels,
        "the swap must show"
    );
    tx.send(Cmd::LoseDevice).unwrap();
    let again = next_frame(&rx, &mut recovered);
    assert_eq!(recovered, 2);
    assert_eq!(
        swapped.image.pixels, again.image.pixels,
        "recovery lost the swapped map"
    );
}

/// The real window hung on "Compiling shaders…": its first request reached the thread before the maps did.
#[test]
fn a_view_asked_for_before_the_content_is_drawn_when_the_content_arrives() {
    let (tx, rx) = start("early-view");
    let mut recovered = 0;
    tx.send(Cmd::Render(VIEW)).unwrap();
    // Long enough for the thread to start and take the request alone.
    std::thread::sleep(Duration::from_secs(2));
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Plane,
        ..testmaps::content(64)
    }))
    .unwrap();
    assert_eq!(next_frame(&rx, &mut recovered).view, VIEW);
}

/// A frame after a failure would clear the message and show the old picture as if the edit had worked.
#[test]
fn a_failed_edit_sends_its_error_and_no_frame() {
    let (tx, rx) = start("failed-edit");
    let mut recovered = 0;
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Plane,
        ..testmaps::content(64)
    }))
    .unwrap();
    tx.send(Cmd::Render(VIEW)).unwrap();
    next_frame(&rx, &mut recovered);

    tx.send(Cmd::SwapMap("a", Arc::new(b"not a dds file".to_vec())))
        .unwrap();
    let reply = rx.recv_timeout(Duration::from_secs(120)).expect("a reply");
    assert!(
        matches!(reply, Reply::Failed(_)),
        "the bad map must report an error"
    );
    assert!(
        rx.recv_timeout(Duration::from_secs(2)).is_err(),
        "nothing may follow the error"
    );
}

/// The Cubemap tab's preview DDS of a cube whose +Z face is `up` and −Z face is `down`, grey elsewhere.
fn cube_dds(up: [f32; 4], down: [f32; 4]) -> Vec<u8> {
    let colour = |i| match i {
        4 => up,
        5 => down,
        _ => [0.2, 0.2, 0.2, 1.0],
    };
    let faces = std::array::from_fn(|i| texcore::image::Rgba32F::new(16, 16, colour(i)));
    texalith::cube::files::preview_dds(&texcore::cube::Cube { size: 16, faces })
}

/// World up is cube +Z (Tessalith Note DS13): the ball's top reflects the +Z face and its bottom the −Z face.
#[test]
fn the_cube_ball_reflects_up_at_its_top() {
    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    let (tx, rx) = start("cube-ball");
    let mut recovered = 0;
    let maps = std::collections::HashMap::from([("e", Arc::new(cube_dds(RED, BLUE)))]);
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Sphere,
        displacement: 1.0,
        maps,
        white: false,
    }))
    .unwrap();
    tx.send(Cmd::Render(View {
        pitch: 0.0,
        w: 256,
        h: 256,
        ..VIEW
    }))
    .unwrap();
    // Seen from level, the ball covers about rows 8..247; a quarter of the way in, the mirror direction is
    // straight up or down.
    let ends = |f: &Frame| {
        (
            f.image.pixels[43 * 256 + 128],
            f.image.pixels[213 * 256 + 128],
        )
    };
    let (top, bottom) = ends(&next_frame(&rx, &mut recovered));
    println!("red up: top {top:?} bottom {bottom:?}");
    assert!(
        top.r() > top.b() && bottom.b() > bottom.r(),
        "top {top:?} bottom {bottom:?}"
    );
    // A new cube on the same slot is swapped in, as the tab does for every change.
    tx.send(Cmd::SwapMap("e", Arc::new(cube_dds(BLUE, RED))))
        .unwrap();
    let (top, bottom) = ends(&next_frame(&rx, &mut recovered));
    println!("blue up: top {top:?} bottom {bottom:?}");
    assert!(
        top.b() > top.r() && bottom.r() > bottom.b(),
        "top {top:?} bottom {bottom:?}"
    );
}

#[test]
fn queued_views_collapse_to_the_newest() {
    let (tx, rx) = start("coalesce");
    let mut recovered = 0;
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Plane,
        ..testmaps::content(64)
    }))
    .unwrap();
    tx.send(Cmd::Render(VIEW)).unwrap();
    next_frame(&rx, &mut recovered);
    for i in 1..=50 {
        tx.send(Cmd::Render(View {
            yaw: i as f32 * 0.01,
            ..VIEW
        }))
        .unwrap();
    }
    // The thread may take the burst in pieces, but the last frame must be the newest view and few frames are drawn.
    let mut frames = 0;
    let newest = loop {
        let f = next_frame(&rx, &mut recovered);
        frames += 1;
        if f.view.yaw == 50.0 * 0.01 {
            break f;
        }
    };
    assert!(frames <= 50);
    assert_eq!(newest.image.size, [320, 240]);
}

/// The Roughness tab's maps, packed as its thread packs them, through the real renderer: the albedo colours the ball,
/// and the roughness and the metal tick change how it is lit. A set with no normal draws too.
#[test]
fn the_roughness_tabs_maps_draw_and_change_the_picture() {
    use texalith::from_normal::maps::Gray;
    use texalith::preview_maps::{albedo_dds, normal_dds, rough_dds};
    let (tx, rx) = start("rough-maps");
    let mut recovered = 0;
    let size = (16, 16);
    let flat = |c: [f32; 4]| vec![c; 256];
    let rough = |v: f32, metal: Option<f32>| {
        rough_dds(
            &Gray {
                width: 16,
                height: 16,
                px: vec![v; 256],
            },
            metal.map(|m| vec![m; 256]).as_deref(),
        )
    };
    let red = albedo_dds(size, &flat([0.8, 0.2, 0.2, 1.0]));
    let maps = std::collections::HashMap::from([
        ("a", Arc::new(red.clone())),
        (
            "n",
            Arc::new(normal_dds(size, &flat([0.5, 0.5, 1.0, 1.0]), false)),
        ),
        ("r", Arc::new(rough(0.9, None))),
    ]);
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Sphere,
        displacement: 1.0,
        maps,
        white: false,
    }))
    .unwrap();
    tx.send(Cmd::Render(VIEW)).unwrap();
    let centre = |f: &Frame| f.image.pixels[120 * 320 + 160];
    let matte = next_frame(&rx, &mut recovered);
    println!("matte red: {:?}", centre(&matte));
    assert!(
        centre(&matte).r() > centre(&matte).b(),
        "a red albedo: {:?}",
        centre(&matte)
    );
    tx.send(Cmd::SwapMap("r", Arc::new(rough(0.1, None))))
        .unwrap();
    let shiny = next_frame(&rx, &mut recovered);
    assert_ne!(
        matte.image.pixels, shiny.image.pixels,
        "the roughness must show"
    );
    tx.send(Cmd::SwapMap("r", Arc::new(rough(0.1, Some(1.0)))))
        .unwrap();
    let metal = next_frame(&rx, &mut recovered);
    assert_ne!(
        shiny.image.pixels, metal.image.pixels,
        "the metal tick must show"
    );
    // An albedo with no normal beside it: two maps, and the ball keeps its colour.
    let maps = std::collections::HashMap::from([
        ("a", Arc::new(albedo_dds(size, &flat([0.2, 0.2, 0.8, 1.0])))),
        ("r", Arc::new(rough(0.9, None))),
    ]);
    tx.send(Cmd::SetContent(Content {
        form: Builtin::Sphere,
        displacement: 1.0,
        maps,
        white: false,
    }))
    .unwrap();
    let blue = next_frame(&rx, &mut recovered);
    println!("matte blue, no normal: {:?}", centre(&blue));
    assert!(
        centre(&blue).b() > centre(&blue).r(),
        "a blue albedo: {:?}",
        centre(&blue)
    );
}
