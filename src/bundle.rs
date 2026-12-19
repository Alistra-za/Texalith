//! The Community Shaders build the 3D preview draws with, and where its compiled shaders are kept.
use std::path::PathBuf;

/// The build `render3d` embeds at the commit pinned in Cargo.toml (Tessalith Note GT1), shown under
/// **Community Shaders** in the Preview panel. `render3d` exports no name for it: check this line when the rev changes.
pub const CS_BUILD: &str = "1.9.0 (AIO build 2026-10-03)";

fn cache_dir_from(local_app_data: Option<std::ffi::OsString>) -> PathBuf {
    local_app_data
        .filter(|v| !v.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("Texalith/shader-cache")
}

/// Per-user folder for compiled shaders. `render3d` keys each entry by its source and removes old ones itself.
pub fn cache_dir() -> PathBuf {
    cache_dir_from(std::env::var_os("LOCALAPPDATA"))
}

#[cfg(test)]
mod tests {
    use super::cache_dir_from;
    use std::ffi::OsString;

    #[test]
    fn empty_localappdata_falls_back_to_temp_dir() {
        let want = std::env::temp_dir().join("Texalith/shader-cache");
        assert_eq!(cache_dir_from(Some(OsString::new())), want);
        assert_eq!(cache_dir_from(None), want);
    }
}
