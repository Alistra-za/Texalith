//! What Cargo.toml must keep true about the Tessalith crates.
const MANIFEST: &str = include_str!("../Cargo.toml");

/// The lines of `Cargo.toml` that are not comments.
fn lines() -> impl Iterator<Item = &'static str> {
    MANIFEST
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
}

/// The lines of one `[section]`.
fn section(name: &str) -> Vec<&'static str> {
    lines()
        .skip_while(|l| l.trim() != name)
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .collect()
}

/// `engine` builds the C++ encoders. The maps and the 3D preview need only `texcore` (Tessalith Note HX7), so the
/// engine is a dev-dependency, for tests/cube_contract.rs.
#[test]
fn the_exe_does_not_link_the_engine() {
    let deps = section("[dependencies]");
    assert!(
        deps.iter().any(|l| l.starts_with("texcore ")),
        "texcore must be a dependency"
    );
    assert!(
        !deps
            .iter()
            .any(|l| l.starts_with("engine ") || l.starts_with("encoders-sys ")),
        "{deps:?}"
    );
    // render3d's test-hooks swap the shaders and the settings: a build with them is not the pinned preview.
    assert!(
        !lines().any(|l| l.contains("test-hooks")),
        "test-hooks must stay off"
    );
}

#[test]
fn every_tessalith_crate_is_at_one_commit() {
    let revs: Vec<&str> = lines()
        .filter_map(|l| l.split_once("Tessalith\", rev = \""))
        .map(|(_, r)| &r[..40])
        .collect();
    assert_eq!(revs.len(), 4, "render3d, nif, texcore and engine");
    assert!(revs.iter().all(|r| *r == revs[0]), "{revs:?}");
}
