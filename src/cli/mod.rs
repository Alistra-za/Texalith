//! Native command-line interface built into `texalith.exe`.
//! Exit codes match Tessalith `sdc`:
//! - 0: success (including unchanged or `--dry-run`)
//! - 2: usage error, invalid/unreadable input, or refused file
//! - 3: internal error (panic)
//! - 4: overwrite refused (target is foreign or an open input and `--overwrite` was not given)

/// Writes human-readable output to stderr, ignoring broken-pipe errors.
#[macro_export]
macro_rules! cli_err {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr().lock(), $($t)*);
    }};
}

pub mod args;
mod cubemap;
mod inspect;
mod material;
mod rnm;
mod roughness;

use crate::export::{self, Planned, Unasked, Verdict};
use crate::marker;
use args::{Cli, Command, WriteArgs};
use clap::Parser;
use serde::Serialize;
use std::path::PathBuf;
use std::process::ExitCode;

pub const EXIT_OK: i32 = 0;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_INTERNAL: i32 = 3;
pub const EXIT_REFUSED: i32 = 4;

#[derive(Debug)]
pub enum CliError {
    Usage(String),
    Internal(String),
}

impl CliError {
    pub fn exit_code(&self) -> i32 {
        match self {
            CliError::Usage(_) => EXIT_USAGE,
            CliError::Internal(_) => EXIT_INTERNAL,
        }
    }
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CliError::Usage(m) | CliError::Internal(m) => f.write_str(m),
        }
    }
}

/// Decides whether `texalith.exe` should attach to its parent console and which redirected
/// standard handles must be saved and restored around `AttachConsole`.
#[cfg(any(windows, test))]
fn console_attach_plan(out_type: u32, err_type: u32) -> (bool, bool, bool) {
    (out_type == 0 || err_type == 0, out_type != 0, err_type != 0)
}

/// On Windows release builds (`windows_subsystem = "windows"`), attaches to the parent console
/// when either stdout or stderr is unattached, preserving any already-redirected handle.
#[cfg(windows)]
fn attach_parent_console_if_needed() {
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const STD_ERROR_HANDLE: u32 = (-12i32) as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    extern "system" {
        fn GetStdHandle(n_std_handle: u32) -> *mut core::ffi::c_void;
        fn SetStdHandle(n_std_handle: u32, h_handle: *mut core::ffi::c_void) -> i32;
        fn GetFileType(h_file: *mut core::ffi::c_void) -> u32;
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    // SAFETY: Standard Win32 kernel32 calls with no Rust aliasing invariants; an invalid/null
    // handle simply returns `FILE_TYPE_UNKNOWN` (0), and saved handles remain valid for the
    // lifetime of the process.
    unsafe {
        let out_h = GetStdHandle(STD_OUTPUT_HANDLE);
        let err_h = GetStdHandle(STD_ERROR_HANDLE);
        let out_t = GetFileType(out_h);
        let err_t = GetFileType(err_h);
        let (attach, preserve_out, preserve_err) = console_attach_plan(out_t, err_t);
        if attach && AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            if preserve_out {
                let _ = SetStdHandle(STD_OUTPUT_HANDLE, out_h);
            }
            if preserve_err {
                let _ = SetStdHandle(STD_ERROR_HANDLE, err_h);
            }
        }
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_needed() {}

#[derive(Debug, Default, Serialize)]
pub struct WriteOutcome {
    pub written: Vec<String>,
    pub unchanged: Vec<String>,
    pub kept: Vec<KeptFile>,
    pub dry_run: bool,
    #[serde(skip)]
    pub refused: bool,
}

#[derive(Debug, Serialize)]
pub struct KeptFile {
    pub path: String,
    pub reason: String,
}

fn verdict_reason(p: &Planned, v: &Verdict) -> String {
    match v {
        Verdict::Foreign => {
            let changed = std::fs::read(&p.path)
                .ok()
                .is_some_and(|b| marker::fits(&b) && marker::read(&b).is_some());
            if changed {
                "made by Texalith, then changed".into()
            } else {
                "not made by Texalith, or its marker was removed".into()
            }
        }
        Verdict::Source => "open input file (never overwritten)".into(),
        Verdict::Unreadable(e) => format!("cannot be read: {e}"),
        _ => String::new(),
    }
}

/// Shared overwrite-safe write path used by all generation subcommands.
/// Never overwrites an input source even with `--overwrite`.
pub fn write_outputs(
    plan: &[Planned],
    sources: &[PathBuf],
    w: &WriteArgs,
) -> Result<WriteOutcome, CliError> {
    let mut outcome = WriteOutcome {
        dry_run: w.dry_run,
        ..Default::default()
    };

    if w.dry_run {
        for p in plan {
            let v = export::check(p, sources);
            match v {
                Verdict::New | Verdict::Ours => {
                    outcome.written.push(p.path.to_string_lossy().into_owned())
                }
                Verdict::Same => outcome
                    .unchanged
                    .push(p.path.to_string_lossy().into_owned()),
                Verdict::Foreign if w.overwrite => {
                    outcome.written.push(p.path.to_string_lossy().into_owned())
                }
                ref other => {
                    outcome.refused = true;
                    outcome.kept.push(KeptFile {
                        path: p.path.to_string_lossy().into_owned(),
                        reason: verdict_reason(p, other),
                    });
                }
            }
        }
        if outcome.refused {
            outcome.written.clear();
            outcome.unchanged.clear();
        }
        return Ok(outcome);
    }

    if w.overwrite {
        let flags = vec![true; plan.len()];
        let report = export::write_report(plan.iter(), sources, &flags, !w.no_backup, true)
            .map_err(CliError::Usage)?;
        if !report.kept.is_empty() {
            outcome.refused = true;
            for (path, v) in report.kept {
                if let Some(p) = plan.iter().find(|p| p.path == path) {
                    outcome.kept.push(KeptFile {
                        path: path.to_string_lossy().into_owned(),
                        reason: verdict_reason(p, &v),
                    });
                }
            }
            return Ok(outcome);
        }
        outcome.written = report
            .written
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        outcome.unchanged = report
            .unchanged
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        return Ok(outcome);
    }

    match export::write_or_ask(plan.iter(), sources).map_err(CliError::Usage)? {
        Unasked::Written(written) => {
            let written_set: std::collections::HashSet<&std::path::Path> =
                written.iter().map(PathBuf::as_path).collect();
            for p in plan {
                if written_set.contains(p.path.as_path()) {
                    outcome.written.push(p.path.to_string_lossy().into_owned());
                } else {
                    outcome
                        .unchanged
                        .push(p.path.to_string_lossy().into_owned());
                }
            }
        }
        Unasked::Ask(verdicts) => {
            outcome.refused = true;
            for (p, v) in plan.iter().zip(&verdicts) {
                if v.asks() {
                    outcome.kept.push(KeptFile {
                        path: p.path.to_string_lossy().into_owned(),
                        reason: verdict_reason(p, v),
                    });
                }
            }
        }
    }
    Ok(outcome)
}

pub fn finite_clamped(v: f32, lo: f32, hi: f32, flag: &str) -> Result<f32, CliError> {
    if !v.is_finite() {
        return Err(CliError::Usage(format!(
            "{flag} must be a finite number, got {v}"
        )));
    }
    Ok(v.clamp(lo, hi))
}

pub fn finite_in_range(v: f32, lo: f32, hi: f32, flag: &str) -> Result<f32, CliError> {
    if !v.is_finite() || !(lo..=hi).contains(&v) {
        return Err(CliError::Usage(format!(
            "{flag} must be a finite number in {lo}..={hi}, got {v}"
        )));
    }
    Ok(v)
}

pub fn print_outcome(written: &[String], unchanged: &[String], kept: &[KeptFile]) {
    for p in written {
        crate::cli_err!("wrote {p}");
    }
    for p in unchanged {
        crate::cli_err!("unchanged {p}");
    }
    for k in kept {
        crate::cli_err!("kept {}: {}", k.path, k.reason);
    }
}

pub fn load_image_checked(
    path: &std::path::Path,
    oversize: impl Fn(&std::path::Path, (u32, u32)) -> Option<String>,
    sanitize: bool,
) -> Result<
    (
        crate::from_normal::files::Source,
        std::sync::Arc<texcore::image::Rgba32F>,
    ),
    CliError,
> {
    if let Some(why) = texcore::load::image_size(path)
        .ok()
        .and_then(|sz| oversize(path, sz))
    {
        return Err(CliError::Usage(why));
    }
    let src = crate::from_normal::files::source(path)
        .map_err(|e| CliError::Usage(format!("Could not read {}: {e}", path.display())))?;
    let (mut img, _) = texcore::load::load_image(path)
        .map_err(|e| CliError::Usage(format!("Could not read {}: {e}", path.display())))?;
    if let Some(why) = oversize(path, (img.width, img.height)) {
        return Err(CliError::Usage(why));
    }
    if sanitize {
        crate::from_normal::open::finite(&mut img);
    }
    Ok((src, std::sync::Arc::new(img)))
}

pub fn emit_json<T: Serialize>(value: &T) -> Result<(), CliError> {
    use std::io::Write as _;
    let line = serde_json::to_string(value).map_err(|e| CliError::Internal(e.to_string()))?;
    let mut out = std::io::stdout().lock();
    if let Err(e) = writeln!(out, "{line}") {
        if e.kind() != std::io::ErrorKind::BrokenPipe {
            return Err(CliError::Internal(format!(
                "Could not write JSON output: {e}"
            )));
        }
    }
    Ok(())
}

pub fn out_dir_for(input: &std::path::Path, explicit: Option<&std::path::Path>) -> PathBuf {
    if let Some(d) = explicit {
        return d.to_path_buf();
    }
    input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf()
}

pub fn load_json_arg(arg: &str) -> Result<String, CliError> {
    let trimmed = arg.trim_start();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        Ok(arg.to_string())
    } else {
        std::fs::read_to_string(arg)
            .map_err(|e| CliError::Usage(format!("Could not read JSON file {arg}: {e}")))
    }
}

fn dispatch(cli: Cli) -> Result<i32, CliError> {
    match cli.cmd {
        Command::Material(a) => material::run(a),
        Command::Rnm(a) => rnm::run(a),
        Command::Cubemap(a) => cubemap::run(a),
        Command::Roughness(a) => roughness::run(a),
        Command::Inspect(a) => inspect::run(a),
    }
}

/// Entry point when `texalith.exe` is invoked with CLI arguments.
pub fn main_cli() -> ExitCode {
    attach_parent_console_if_needed();
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() {
                EXIT_USAGE as u8
            } else {
                EXIT_OK as u8
            };
            let _ = e.print();
            return ExitCode::from(code);
        }
    };
    match std::panic::catch_unwind(|| dispatch(cli)) {
        Ok(Ok(code)) => ExitCode::from(code as u8),
        Ok(Err(e)) => {
            cli_err!("texalith: {e}");
            ExitCode::from(e.exit_code() as u8)
        }
        Err(_) => {
            cli_err!("texalith: internal error");
            ExitCode::from(EXIT_INTERNAL as u8)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::console_attach_plan;

    #[test]
    fn console_attach_plan_handles_single_and_both_redirections() {
        assert_eq!(console_attach_plan(0, 0), (true, false, false));
        assert_eq!(console_attach_plan(0, 3), (true, false, true));
        assert_eq!(console_attach_plan(3, 0), (true, true, false));
        assert_eq!(console_attach_plan(3, 3), (false, true, true));
    }
}
