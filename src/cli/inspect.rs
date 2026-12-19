//! `texalith inspect <FILE>...` subcommand.
use super::args::InspectArgs;
use super::{emit_json, CliError, EXIT_OK};
use crate::marker::{self, Marker};
use serde::Serialize;

#[derive(Serialize)]
struct FileInfo {
    path: String,
    width: u32,
    height: u32,
    is_ours: bool,
    marker: Option<Marker>,
}

#[derive(Serialize)]
struct InspectReport {
    command: &'static str,
    files: Vec<FileInfo>,
}

pub fn run(a: InspectArgs) -> Result<i32, CliError> {
    let mut files = Vec::with_capacity(a.files.len());
    for path in &a.files {
        let (width, height) = texcore::load::image_size(path)
            .map_err(|e| CliError::Usage(format!("Could not read {}: {e}", path.display())))?;
        let (m, ours) = {
            use std::io::Read as _;
            let mut file = std::fs::File::open(path)
                .map_err(|e| CliError::Usage(format!("Could not read {}: {e}", path.display())))?;
            let mut sig = [0u8; 8];
            let n = file
                .read(&mut sig)
                .map_err(|e| CliError::Usage(format!("Could not read {}: {e}", path.display())))?;
            if n == 8 && sig == *b"\x89PNG\r\n\x1a\n" {
                let mut bytes = Vec::with_capacity(64);
                bytes.extend_from_slice(&sig);
                file.read_to_end(&mut bytes).map_err(|e| {
                    CliError::Usage(format!("Could not read {}: {e}", path.display()))
                })?;
                marker::inspect(&bytes)
            } else {
                (None, false)
            }
        };
        files.push(FileInfo {
            path: path.to_string_lossy().into_owned(),
            width,
            height,
            is_ours: ours,
            marker: m,
        });
    }
    if a.json {
        emit_json(&InspectReport {
            command: "inspect",
            files,
        })?;
    } else {
        for f in &files {
            match &f.marker {
                Some(m) => crate::cli_err!(
                    "{}: {}x{}, Texalith {} {:?} (unmodified: {})",
                    f.path,
                    f.width,
                    f.height,
                    m.version,
                    m.kind,
                    f.is_ours
                ),
                None => crate::cli_err!("{}: {}x{}, no Texalith marker", f.path, f.width, f.height),
            }
        }
    }
    Ok(EXIT_OK)
}
