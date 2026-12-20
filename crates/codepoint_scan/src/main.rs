//! Scan text files for em dash and en dash codepoints.
//!
//! A std only Rust port of the setup scanner. It counts U+2014 and
//! U+2013 in every file under the scan root and exits 1 when either
//! count is nonzero. What it counts, the counts it prints, the
//! directory names it excludes below the scan root, and the binary
//! suffixes it skips match the setup scanner, and five differences
//! from that scanner stand named here as deliberate behaviour of
//! the port. The excluded directory names add target, the cargo
//! output directory, because in a Rust repo that is the generated
//! directory the gitignore names, and the scanner must be able to
//! run over a tree the local gate has already built in. The scan
//! root defaults to the current directory, where the setup scanner
//! defaulted to the root of the repo it shipped in, and this repo's
//! gate runs the scan from the root of the tree it gates, so the
//! current directory the port defaults to is that root and no root
//! argument is named. A scan root that does not
//! stand is a scan error at exit 2, where the setup scanner exited
//! 0 with zero counts. A file that cannot be read is a clean scan
//! error at exit 2, where the setup scanner let the failure escape
//! as a traceback at exit 1.
//! An argument standing after the scan root is a scan error at
//! exit 2, where the setup scanner took the first argument as the
//! root and ignored the rest. The walk excludes directories by name
//! below the scan root, so the name of an ancestor of the root can
//! never exclude the root itself, and every file the walk reaches
//! is scanned, whatever its name or suffix, apart from the known
//! binary suffixes, and a file that does not decode as UTF-8 fails
//! the scan loudly instead of passing unseen. Two limits of the
//! walk stand named rather than fixed, exactly as they stood under
//! the setup scanner. A directory that stands in the tree only as
//! a symlink is not descended into, so the files beneath it pass
//! unscanned, and a FIFO standing in the tree blocks the read that
//! reaches it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const EM_DASH: char = '\u{2014}';
const EN_DASH: char = '\u{2013}';
const BINARY_SUFFIXES: [&str; 13] = [
    "png", "jpg", "jpeg", "gif", "ico", "webp", "pdf", "zip", "gz", "tar", "whl", "so", "dylib",
];
const EXCLUDED_DIRS: [&str; 9] = [
    ".git",
    "__pycache__",
    ".pytest_cache",
    ".venv",
    "venv",
    "node_modules",
    "build",
    "dist",
    "target",
];

struct ScanError(String);

impl ScanError {
    /// Answer the scan error for a path the scanner cannot
    /// read, the one sentence the directory read, the entry
    /// iteration, the entry's file type, and the file read
    /// state for that case, from the path the seat names and
    /// the io error it met.
    fn cannot_read(path: &Path, err: std::io::Error) -> Self {
        ScanError(format!("cannot read {}, {err}", path.display()))
    }
}

fn has_binary_suffix(path: &Path) -> bool {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) => BINARY_SUFFIXES.contains(&ext.to_lowercase().as_str()),
        None => false,
    }
}

fn collect(root: &Path, out: &mut Vec<PathBuf>) -> Result<(), ScanError> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(root).map_err(|err| ScanError::cannot_read(root, err))?;
    for entry in entries {
        let entry = entry.map_err(|err| ScanError::cannot_read(root, err))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|err| ScanError::cannot_read(&path, err))?;
        if file_type.is_dir() {
            dirs.push(path);
        } else if !file_type.is_symlink() || !path.is_dir() {
            files.push(path);
        }
    }
    dirs.sort();
    files.sort();
    for file in files {
        if !has_binary_suffix(&file) {
            out.push(file);
        }
    }
    for dir in dirs {
        let name = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !EXCLUDED_DIRS.contains(&name.as_str()) {
            collect(&dir, out)?;
        }
    }
    Ok(())
}

fn scan(root: &Path) -> Result<(usize, usize), ScanError> {
    let mut files = Vec::new();
    collect(root, &mut files)?;
    let mut em_count = 0;
    let mut en_count = 0;
    for path in &files {
        let bytes = std::fs::read(path).map_err(|err| ScanError::cannot_read(path, err))?;
        let text = std::str::from_utf8(&bytes).map_err(|err| {
            ScanError(format!("cannot decode {} as UTF-8, {err}", path.display()))
        })?;
        let file_em = text.matches(EM_DASH).count();
        let file_en = text.matches(EN_DASH).count();
        if file_em > 0 || file_en > 0 {
            out_line(format_args!(
                "{}: em dash {file_em}, en dash {file_en}",
                path.display()
            ));
        }
        em_count += file_em;
        en_count += file_en;
    }
    Ok((em_count, en_count))
}

/// Write one line of scan output through a locked stdout
/// handle, and end the process at the scan error exit when
/// the write fails (DB-A24).
///
/// The printing macros panic on a failed write, so a scan
/// piped into a reader that closes early died with a panic
/// message at exit 101. A failed write is a failure of the
/// scan, reported by its error exit code alone, the same
/// checked writer shape the command line takes for DB-A8
/// with the exit this binary reserves for its errors.
fn out_line(args: std::fmt::Arguments) {
    write_line(std::io::stdout().lock(), args);
}

/// Write the scan error line through a locked stderr
/// handle, with the same failure shape as out_line.
fn err_line(args: std::fmt::Arguments) {
    write_line(std::io::stderr().lock(), args);
}

/// Write one line through a locked stream handle, and end
/// the process at the scan error exit when the write fails.
/// The one checked writer body both named writers stand on.
fn write_line(mut handle: impl std::io::Write, args: std::fmt::Arguments) {
    if writeln!(handle, "{args}").is_err() {
        std::process::exit(2);
    }
}

fn main() -> ExitCode {
    if std::env::args_os().nth(2).is_some() {
        err_line(format_args!(
            "scan error, the scan takes at most one argument, the scan root"
        ));
        return ExitCode::from(2);
    }
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    match scan(&root) {
        Ok((em_count, en_count)) => {
            out_line(format_args!("em dash U+2014 count {em_count}"));
            out_line(format_args!("en dash U+2013 count {en_count}"));
            if em_count > 0 || en_count > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::from(0)
            }
        }
        Err(ScanError(message)) => {
            err_line(format_args!("scan error, {message}"));
            ExitCode::from(2)
        }
    }
}
