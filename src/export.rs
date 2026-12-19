//! The overwrite check and the all-or-nothing write of a set of outputs. The rollback follows Tessalith's
//! `write_all` (`crates/gui/src/model/from_normal.rs` at 36384560, GPL-3.0).
use crate::marker;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use texcore::dds::write_atomic;

/// One output to write.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// What is at a planned path now.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Nothing there.
    New,
    /// The planned bytes already.
    Same,
    /// A Texalith file whose marker proves its pixels: replaced without asking.
    Ours,
    /// Anything else: kept unless the user ticks it.
    Foreign,
    /// Something that cannot be read: always kept.
    Unreadable(String),
    /// A file open in Texalith, in any tab: always kept, even when it is Texalith's own.
    Source,
}

/// The last part of `p` as text, or nothing when it has none.
pub fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Whether `s` ends with ASCII `tail` (case-insensitive), with no allocation.
pub(crate) fn ends_with_ascii_ci(s: &str, tail: &str) -> bool {
    debug_assert!(tail.is_ascii());
    s.len() >= tail.len()
        && s.as_bytes()[s.len() - tail.len()..].eq_ignore_ascii_case(tail.as_bytes())
}

/// `s` without trailing ASCII `tail` (case-insensitive), when something remains before `tail`.
pub(crate) fn strip_suffix_ascii_ci<'a>(s: &'a str, tail: &str) -> Option<&'a str> {
    debug_assert!(tail.is_ascii());
    let cut = s.len().checked_sub(tail.len())?;
    (cut > 0 && s.as_bytes()[cut..].eq_ignore_ascii_case(tail.as_bytes())).then(|| &s[..cut])
}

impl Verdict {
    /// The file is kept unless the user says otherwise, so Save asks before it writes anything.
    pub fn asks(&self) -> bool {
        matches!(
            self,
            Verdict::Foreign | Verdict::Unreadable(_) | Verdict::Source
        )
    }
}

struct Inspected {
    verdict: Verdict,
    old: Option<Vec<u8>>,
    /// True when `verdict` is `Foreign` and the existing PNG still carries a `tool == "Texalith"` marker.
    texalith_changed: bool,
}

/// The verdict, existing bytes (when replaceable), and changed-Texalith flag. `sources` are the files open in
/// Texalith.
fn inspect(p: &Planned, sources: &[PathBuf]) -> Inspected {
    // Canonical paths, so another spelling (case on Windows, `..`) of an open file still matches.
    if let Ok(a) = fs::canonicalize(&p.path) {
        if sources
            .iter()
            .any(|s| fs::canonicalize(s).is_ok_and(|b| a == b))
        {
            return Inspected {
                verdict: Verdict::Source,
                old: None,
                texalith_changed: false,
            };
        }
    }
    // One read: the same bytes give the verdict, the Foreign reason, and what a failed write puts back.
    match fs::read(&p.path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Inspected {
            verdict: Verdict::New,
            old: None,
            texalith_changed: false,
        },
        Err(e) => Inspected {
            verdict: Verdict::Unreadable(e.to_string()),
            old: None,
            texalith_changed: false,
        },
        Ok(b) if b == p.bytes => Inspected {
            verdict: Verdict::Same,
            old: None,
            texalith_changed: false,
        },
        Ok(b) => {
            let (m, ours) = marker::inspect(&b);
            if ours {
                Inspected {
                    verdict: Verdict::Ours,
                    old: Some(b),
                    texalith_changed: false,
                }
            } else {
                let texalith_changed = m.is_some_and(|m| m.tool == marker::KEYWORD);
                Inspected {
                    verdict: Verdict::Foreign,
                    old: Some(b),
                    texalith_changed,
                }
            }
        }
    }
}

/// `sources` are the files open in Texalith.
pub fn check(p: &Planned, sources: &[PathBuf]) -> Verdict {
    inspect(p, sources).verdict
}

pub(crate) fn check_detail(p: &Planned, sources: &[PathBuf]) -> (Verdict, bool) {
    let i = inspect(p, sources);
    (i.verdict, i.texalith_changed)
}

fn candidate_matches(candidate: &Path, old: &[u8]) -> bool {
    fs::metadata(candidate).is_ok_and(|m| m.is_file() && m.len() == old.len() as u64)
        && fs::read(candidate).is_ok_and(|have| have == old)
}

static BACKUP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Saves `old` into `<dir>/_sdc/texalith-backup/<name>` (or `-2`, `-3`, ...), reusing an identical
/// existing backup and never clobbering a different file or concurrent writer.
fn write_backup(path: &Path, old: &[u8]) -> io::Result<PathBuf> {
    write_backup_with(path, old, true)
}

fn write_backup_with(path: &Path, old: &[u8], use_hard_link: bool) -> io::Result<PathBuf> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .join("_sdc")
        .join("texalith-backup");
    fs::create_dir_all(&dir)?;
    let name = Path::new(path.file_name().unwrap_or_default());
    let (stem, ext) = (
        name.file_stem().unwrap_or_default().to_string_lossy(),
        name.extension(),
    );
    let tmp = if use_hard_link {
        let seq = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
        let t = dir.join(format!(".texalith-tmp-{}-{seq}", std::process::id()));
        let mut f = OpenOptions::new().write(true).create_new(true).open(&t)?;
        if let Err(e) = f.write_all(old).and_then(|()| f.flush()) {
            drop(f);
            let _ = fs::remove_file(&t);
            return Err(e);
        }
        Some(t)
    } else {
        None
    };
    let cleanup = |res: io::Result<PathBuf>| {
        if let Some(t) = &tmp {
            let _ = fs::remove_file(t);
        }
        res
    };
    let mut try_link = tmp.is_some();
    for n in 1u64.. {
        let candidate = match (n, ext) {
            (1, _) => dir.join(name),
            (_, Some(e)) => dir.join(format!("{stem}-{n}.{}", e.to_string_lossy())),
            (_, None) => dir.join(format!("{stem}-{n}")),
        };
        if try_link {
            let tmp_path = tmp.as_deref().expect("checked");
            match fs::hard_link(tmp_path, &candidate) {
                Ok(()) => return cleanup(Ok(candidate)),
                Err(e)
                    if e.kind() == ErrorKind::AlreadyExists
                        || (e.kind() == ErrorKind::PermissionDenied && candidate.is_dir()) =>
                {
                    if candidate_matches(&candidate, old) {
                        return cleanup(Ok(candidate));
                    }
                    continue;
                }
                // FAT32/exFAT/SMB may reject hard links with Unsupported, PermissionDenied, or Other.
                Err(_) => try_link = false,
            }
        }
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut f) => {
                if let Err(e) = f.write_all(old).and_then(|()| f.flush()) {
                    drop(f);
                    let _ = fs::remove_file(&candidate);
                    return cleanup(Err(e));
                }
                return cleanup(Ok(candidate));
            }
            Err(e)
                if e.kind() == ErrorKind::AlreadyExists
                    || (e.kind() == ErrorKind::PermissionDenied && candidate.is_dir()) =>
            {
                if candidate_matches(&candidate, old) {
                    return cleanup(Ok(candidate));
                }
            }
            Err(e) => return cleanup(Err(e)),
        }
    }
    cleanup(Err(io::Error::other("no unused backup name")))
}

/// Live outcome of an [`export::write_report`] pass.
#[derive(Debug, Default)]
pub struct WriteReport {
    pub written: Vec<PathBuf>,
    pub unchanged: Vec<PathBuf>,
    pub kept: Vec<(PathBuf, Verdict)>,
}

/// An entry to write and the bytes it replaces, `None` for a new file.
type Todo<'a> = (&'a Planned, Option<Vec<u8>>);

/// Writes every entry. If a write fails, the files already written get their old bytes back, or are removed when
/// they were new, and the error names the failing path. Returns the paths written.
fn commit(todo: Vec<Todo>) -> Result<Vec<PathBuf>, String> {
    // shortcut: a file created between the check and the rename is replaced, as in Tessalith.
    for (i, (p, _)) in todo.iter().enumerate() {
        if let Err(e) = write_atomic(&p.path, &p.bytes) {
            let mut msg = format!("{}: {e}", p.path.display());
            for (q, old) in todo[..i].iter().rev() {
                let undo = match old {
                    Some(old) => write_atomic(&q.path, old),
                    None => fs::remove_file(&q.path),
                };
                if let Err(e) = undo {
                    msg.push_str(&format!("; {} could not be undone: {e}", q.path.display()));
                }
            }
            return Err(msg);
        }
    }
    Ok(todo.into_iter().map(|(p, _)| p.path.clone()).collect())
}

/// Live inspect + backup + all-or-nothing commit. `kept` contains `Source`, `Unreadable`, and
/// unapproved `Foreign` entries. When `abort_on_unapproved` is true and `kept` is non-empty, no
/// backups or target files are written.
pub fn write_report<'a>(
    plan: impl IntoIterator<Item = &'a Planned>,
    sources: &[PathBuf],
    overwrite_foreign: &[bool],
    backup: bool,
    abort_on_unapproved: bool,
) -> Result<WriteReport, String> {
    let mut todo: Vec<Todo> = vec![];
    let mut to_backup: Vec<(&Path, Vec<u8>)> = vec![];
    let mut unchanged = vec![];
    let mut kept = vec![];
    for (i, p) in plan.into_iter().enumerate() {
        let ins = inspect(p, sources);
        match (ins.verdict, ins.old) {
            (Verdict::New, _) => todo.push((p, None)),
            (Verdict::Ours, old) => todo.push((p, old)),
            (Verdict::Same, _) => unchanged.push(p.path.clone()),
            (Verdict::Foreign, Some(old)) if overwrite_foreign.get(i).copied().unwrap_or(false) => {
                if backup {
                    to_backup.push((&p.path, old.clone()));
                }
                todo.push((p, Some(old)));
            }
            (v, _) => kept.push((p.path.clone(), v)),
        }
    }
    if abort_on_unapproved && !kept.is_empty() {
        return Ok(WriteReport {
            written: vec![],
            unchanged: vec![],
            kept,
        });
    }
    for (path, old) in to_backup {
        write_backup(path, &old).map_err(|e| format!("backup {}: {e}", path.display()))?;
    }
    let written = commit(todo)?;
    Ok(WriteReport {
        written,
        unchanged,
        kept,
    })
}

/// Writes every `New` and `Ours` entry, and each `Foreign` entry whose `overwrite_foreign[i]` is true (first copied to
/// `<dir>/_sdc/texalith-backup/` with `backup`, see [`write_backup`]). `Same` is skipped; `Unreadable` and `Source`
/// are kept. All or nothing, see [`commit`]. The disk is checked here, not taken from an earlier check: the dialog
/// may have been open for a while.
pub fn write<'a>(
    plan: impl IntoIterator<Item = &'a Planned>,
    sources: &[PathBuf],
    overwrite_foreign: &[bool],
    backup: bool,
) -> Result<Vec<PathBuf>, String> {
    write_report(plan, sources, overwrite_foreign, backup, false).map(|r| r.written)
}

/// What [`write_or_ask`] did.
pub enum Unasked {
    /// No file needed a choice: these paths were written.
    Written(Vec<PathBuf>),
    /// Some file would be kept, so nothing was written. One verdict per entry.
    Ask(Vec<Verdict>),
}

pub(crate) enum UnaskedDetail {
    Written(Vec<PathBuf>),
    Ask(Vec<(Verdict, bool)>),
}

/// The write of a Save nobody was asked about yet, with one look at the disk: when a file would be kept
/// ([`Verdict::asks`]) nothing is written and every verdict comes back for the dialog.
pub(crate) fn write_or_ask_detail<'a>(
    plan: impl IntoIterator<Item = &'a Planned>,
    sources: &[PathBuf],
) -> Result<UnaskedDetail, String> {
    let found: Vec<_> = plan.into_iter().map(|p| (p, inspect(p, sources))).collect();
    if found.iter().any(|(_, ins)| ins.verdict.asks()) {
        return Ok(UnaskedDetail::Ask(
            found
                .into_iter()
                .map(|(_, ins)| (ins.verdict, ins.texalith_changed))
                .collect(),
        ));
    }
    let todo = found
        .into_iter()
        .filter(|(_, ins)| ins.verdict != Verdict::Same)
        .map(|(p, ins)| (p, ins.old))
        .collect();
    commit(todo).map(UnaskedDetail::Written)
}

pub fn write_or_ask<'a>(
    plan: impl IntoIterator<Item = &'a Planned>,
    sources: &[PathBuf],
) -> Result<Unasked, String> {
    match write_or_ask_detail(plan, sources)? {
        UnaskedDetail::Written(w) => Ok(Unasked::Written(w)),
        UnaskedDetail::Ask(v) => Ok(Unasked::Ask(v.into_iter().map(|(v, _)| v).collect())),
    }
}

/// `name`, or `name` with 1, 2, … before its extension: the first whose path in `folder` is none of `taken`.
/// Paths are compared without regard to case or slash direction, and files that exist also by their real path,
/// because one file can be reached by several spellings (a junction, a mapped drive, `..`).
// shortcut: every call canonicalizes each taken file, and the tabs call this once a frame; cache per folder and
// file list if a column on a network drive stutters.
pub fn free_name(folder: &Path, name: &str, taken: &[&Path]) -> String {
    let key = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    let taken: Vec<(String, Option<PathBuf>)> = taken
        .iter()
        .map(|p| (key(p), p.canonicalize().ok()))
        .collect();
    let is_taken = |p: &Path| {
        let (k, real) = (key(p), p.canonicalize().ok());
        taken
            .iter()
            .any(|(tk, treal)| *tk == k || (real.is_some() && *treal == real))
    };
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    (0u32..)
        .map(|n| match (n, ext) {
            (0, _) => name.to_string(),
            (_, "") => format!("{stem}{n}"),
            _ => format!("{stem}{n}.{ext}"),
        })
        .find(|c| !is_taken(&folder.join(c)))
        .expect("an unbounded range")
}

/// Cached result of [`free_name`], avoiding per-frame `fs::canonicalize` syscalls and allocations.
#[derive(Default)]
pub struct NameCache {
    folder: PathBuf,
    source: PathBuf,
    flag: bool,
    taken: Vec<PathBuf>,
    name: Option<String>,
}

impl NameCache {
    /// Returns the cached free name for `(folder, source, flag, taken)`, calling `compute_base` and `free_name`
    /// only when an input changed.
    pub fn get<'a>(
        &mut self,
        folder: &Path,
        source: &Path,
        flag: bool,
        taken: impl Iterator<Item = &'a Path> + Clone,
        compute_base: impl FnOnce() -> String,
    ) -> &str {
        let same = self.name.is_some()
            && self.folder == folder
            && self.source == source
            && self.flag == flag
            && {
                let mut it = taken.clone();
                self.taken.iter().all(|p| it.next() == Some(p.as_path())) && it.next().is_none()
            };
        if !same {
            self.folder.clear();
            self.folder.push(folder);
            self.source.clear();
            self.source.push(source);
            self.flag = flag;
            self.taken.clear();
            self.taken.extend(taken.map(Path::to_path_buf));
            let base = compute_base();
            let refs: Vec<&Path> = self.taken.iter().map(PathBuf::as_path).collect();
            self.name = Some(free_name(folder, &base, &refs));
        }
        self.name.as_deref().expect("set above")
    }

    pub fn cached(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_the_first_free_number() {
        let d = Path::new("C:/tex/rock");
        let (base, layer) = (d.join("rock_n.png"), d.join("ROCK_N1.png"));
        assert_eq!(free_name(d, "rock_n.png", &[]), "rock_n.png");
        assert_eq!(
            free_name(Path::new("C:/tex/out"), "rock_n.png", &[&base]),
            "rock_n.png"
        );
        assert_eq!(free_name(d, "rock_n.png", &[&base]), "rock_n1.png");
        assert_eq!(
            free_name(Path::new("C:\\tex\\rock"), "rock_n.png", &[&base, &layer]),
            "rock_n2.png"
        );
        assert_eq!(
            free_name(d, "Rock_cnr.png", &[&d.join("rock_cnr.png")]),
            "Rock_cnr1.png"
        );
    }

    #[test]
    fn a_taken_file_reached_by_another_spelling_of_the_folder_moves_on() {
        let d = std::env::temp_dir().join(format!("texalith-free-name-{}", std::process::id()));
        let sub = d.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let (base, layer) = (d.join("rock_n.png"), d.join("rock_n1.png"));
        std::fs::write(&base, b"b").unwrap();
        std::fs::write(&layer, b"l").unwrap();
        // The same folder through `sub\..`: the text differs, the files are the same.
        assert_eq!(
            free_name(&sub.join(".."), "rock_n.png", &[&base, &layer]),
            "rock_n2.png"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn write_backup_skips_directories_and_concurrent_writers() {
        for use_hard_link in [true, false] {
            let d = std::env::temp_dir().join(format!(
                "texalith-backup-{}-{use_hard_link}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&d);
            let backup_dir = d.join("_sdc").join("texalith-backup");
            fs::create_dir_all(backup_dir.join("rock.png")).unwrap(); // occupies slot 1
            let target = d.join("rock.png");
            let b1 = write_backup_with(&target, b"first", use_hard_link).unwrap();
            assert_eq!(file_name(&b1), "rock-2.png");
            assert_eq!(fs::read(&b1).unwrap(), b"first");

            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let mut handles = vec![];
            for payload in [b"thread-a".to_vec(), b"thread-b".to_vec()] {
                let (t, bar) = (target.clone(), barrier.clone());
                handles.push(std::thread::spawn(move || {
                    bar.wait();
                    write_backup_with(&t, &payload, use_hard_link).unwrap()
                }));
            }
            let p1 = handles.pop().unwrap().join().unwrap();
            let p2 = handles.pop().unwrap().join().unwrap();
            assert_ne!(p1, p2);
            let mut got = vec![fs::read(&p1).unwrap(), fs::read(&p2).unwrap()];
            got.sort();
            assert_eq!(got, vec![b"thread-a".to_vec(), b"thread-b".to_vec()]);
            let _ = fs::remove_dir_all(&d);
        }
    }
}
