//! Integration pins for the workspace codepoint_scan binary.
//!
//! Moved from root tests/setup.rs in slice DB-S4 when codepoint_scan
//! moved into its own non-published workspace crate under DB-25.

use std::path::{Path, PathBuf};
use std::process::Command;

struct ScanOutput {
    status: i32,
    stdout: String,
    stderr: String,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dibs-scan-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn scan_tree(root: &Path) -> ScanOutput {
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(root)
        .output()
        .unwrap();
    ScanOutput {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn scan_tree_with_surplus(root: &Path, surplus: &Path) -> ScanOutput {
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(root)
        .arg(surplus)
        .output()
        .unwrap();
    ScanOutput {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn scan_current_dir(root: &Path) -> ScanOutput {
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .current_dir(root)
        .output()
        .unwrap();
    ScanOutput {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[test]
fn codepoint_scan_reports_zero_for_the_repo() {
    let root = repo_root();
    assert!(root.join("AGENTS.md").is_file());
    assert!(root.join("CONTRACT.md").is_file());
    let result = scan_tree(&root);
    assert_eq!(result.status, 0, "{}", result.stdout);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
}

#[test]
fn codepoint_scan_refuses_an_argument_after_the_root() {
    let dir = temp_dir("surplus-argument");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let surplus = temp_dir("surplus-other");
    let result = scan_tree_with_surplus(&dir, &surplus);
    assert_eq!(result.status, 2, "{}", result.stdout);
    assert!(
        result
            .stderr
            .contains("scan error, the scan takes at most one argument, the scan root"),
        "{}",
        result.stderr
    );
}

#[test]
fn codepoint_scan_refuses_an_extra_argument_before_scanning() {
    let dir = temp_dir("surplus-before-scan");
    std::fs::write(dir.join("note.md"), "a\u{2014}b").unwrap();
    let surplus = temp_dir("surplus-before-scan-other");
    let result = scan_tree_with_surplus(&dir, &surplus);
    assert_eq!(result.status, 2, "{}", result.stdout);
    assert!(
        result
            .stderr
            .contains("scan error, the scan takes at most one argument, the scan root"),
        "{}",
        result.stderr
    );
    assert!(!result.stdout.contains("em dash U+2014 count"));
}

#[test]
fn codepoint_scan_with_no_argument_scans_the_current_directory() {
    let dir = temp_dir("no-argument");
    std::fs::write(dir.join("note.md"), "a\u{2014}b").unwrap();
    let result = scan_current_dir(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_counts_an_em_dash() {
    let dir = temp_dir("em-dash");
    std::fs::write(dir.join("note.md"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
    assert!(result.stdout.contains("note.md"));
}

#[test]
fn codepoint_scan_counts_repeated_dashes_in_one_file() {
    // The counting judgement itself, staged past one. Every
    // dash pin standing stages exactly one dash in its file,
    // so a scanner that counted the files carrying a dash
    // rather than the dashes themselves would print the same
    // totals on every staged tree and pass the whole suite.
    // This pin stages one file carrying two em dashes and
    // one en dash and asserts both total lines and the per
    // file line whole, so the file counting scanner answers
    // one and one here and fails.
    let dir = temp_dir("repeated-dashes");
    std::fs::write(dir.join("note.md"), "a\u{2014}b\u{2014}c\u{2013}d").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    let lines: Vec<&str> = result.stdout.lines().collect();
    assert!(
        lines.contains(&"em dash U+2014 count 2"),
        "{}",
        result.stdout
    );
    assert!(
        lines.contains(&"en dash U+2013 count 1"),
        "{}",
        result.stdout
    );
    let hit_line = format!("{}: em dash 2, en dash 1", dir.join("note.md").display());
    assert!(lines.contains(&hit_line.as_str()), "{}", result.stdout);
}

#[test]
fn codepoint_scan_counts_an_en_dash() {
    let dir = temp_dir("en-dash");
    std::fs::write(dir.join("note.md"), "a\u{2013}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("en dash U+2013 count 1"));
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    let hit_line = format!("{}: em dash 0, en dash 1", dir.join("note.md").display());
    assert!(result.stdout.contains(&hit_line), "{}", result.stdout);
}

#[test]
fn codepoint_scan_counts_each_file_and_sums_both_tallies() {
    // Two files carrying different known counts of both
    // dashes. The pin asserts each file's hit line whole, in
    // the walk's sorted order, and both tallies at their
    // sums, so a scanner that fed each dash into both
    // tallies, printed the running tallies in a hit line, or
    // lost the second file's counts on the way to the sum
    // fails here where every one file pin standing passes it.
    let dir = temp_dir("two-files");
    std::fs::write(dir.join("a-first.md"), "a\u{2014}b\u{2014}c\u{2013}d").unwrap();
    std::fs::write(
        dir.join("b-second.md"),
        "a\u{2013}b\u{2013}c\u{2013}d\u{2014}e",
    )
    .unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    let first_line = format!("{}: em dash 2, en dash 1", dir.join("a-first.md").display());
    let second_line = format!(
        "{}: em dash 1, en dash 3",
        dir.join("b-second.md").display()
    );
    let first_at = result
        .stdout
        .find(&first_line)
        .unwrap_or_else(|| panic!("missing hit line {first_line} in {}", result.stdout));
    let second_at = result
        .stdout
        .find(&second_line)
        .unwrap_or_else(|| panic!("missing hit line {second_line} in {}", result.stdout));
    assert!(
        first_at < second_at,
        "hit lines out of order in {}",
        result.stdout
    );
    assert!(result.stdout.contains("em dash U+2014 count 3"));
    assert!(result.stdout.contains("en dash U+2013 count 4"));
}

#[test]
fn codepoint_scan_scans_a_root_under_an_excluded_ancestor() {
    let dir = temp_dir("excluded-ancestor").join("venv").join("tree");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("note.md"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_skips_excluded_dirs_below_the_root() {
    let dir = temp_dir("excluded-dirs");
    let cache = dir.join("build");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("note.md"), "a\u{2014}b").unwrap();
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
}

#[test]
fn codepoint_scan_descends_into_a_plain_subdirectory() {
    // The descent itself, in the counting direction. Every
    // dash pin standing stages its dash at the scan root or
    // inside a directory the walk must skip, so a walk that
    // never recursed would pass them all. This pin stages a
    // clean file at the root beside a plain subdirectory
    // holding one em dash, and asserts the nested file's hit
    // line whole, so the non recursing walk answers at exit 0
    // with both tallies at zero here.
    let dir = temp_dir("plain-subdirectory");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let nested = dir.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("note.md"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
    let hit_line = format!("{}: em dash 1, en dash 0", nested.join("note.md").display());
    assert!(result.stdout.contains(&hit_line), "{}", result.stdout);
}

#[test]
fn codepoint_scan_skips_every_excluded_dir_name_below_the_root() {
    let dir = temp_dir("excluded-dirs-all");
    for name in [
        ".git",
        "__pycache__",
        ".pytest_cache",
        ".venv",
        "venv",
        "node_modules",
        "build",
        "dist",
        "target",
    ] {
        let sub = dir.join(name);
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("note.md"), "a\u{2014}b").unwrap();
    }
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));

    let control = temp_dir("excluded-dirs-all-control");
    std::fs::write(control.join("note.md"), "a\u{2014}b").unwrap();
    let control_result = scan_tree(&control);
    assert_eq!(control_result.status, 1);
    assert!(control_result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_fails_loudly_on_undecodable_input() {
    let dir = temp_dir("undecodable");
    std::fs::write(dir.join("note.md"), b"\xff\xfe not utf-8").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 2);
    assert!(result.stderr.contains("note.md"));
}

#[test]
fn codepoint_scan_refuses_a_file_as_its_root() {
    // The scan error family's file root member. The family's
    // other members stand staged, the root that does not
    // stand, the undecodable file, the cannot read seats
    // below the root, and the surplus argument, and a walk
    // that treated a file root as an empty tree would print
    // the zero counts at exit 0 and pass them all. This pin
    // drives the scan with a regular file itself as the root
    // and asserts the scan error at exit 2, carrying the
    // fixed words and the file's name, and asserting nothing
    // about the operating system text that follows, which
    // differs by platform.
    let dir = temp_dir("file-root");
    let file = dir.join("note.md");
    std::fs::write(&file, "clean").unwrap();
    let result = scan_tree(&file);
    assert_eq!(result.status, 2, "{}", result.stdout);
    assert!(
        result.stderr.contains("scan error, cannot read"),
        "{}",
        result.stderr
    );
    assert!(result.stderr.contains("note.md"), "{}", result.stderr);
}

#[test]
fn codepoint_scan_counts_a_dash_in_a_file_with_no_suffix() {
    let dir = temp_dir("no-suffix");
    std::fs::write(dir.join("LICENSE"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_counts_a_dash_in_an_uppercase_suffix_file() {
    let dir = temp_dir("upper-suffix");
    std::fs::write(dir.join("UPPER.MD"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[test]
fn codepoint_scan_skips_a_file_with_an_uppercase_binary_suffix() {
    let dir = temp_dir("upper-binary");
    std::fs::write(dir.join("FAKE.PNG"), "a\u{2014}b").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
}

#[test]
fn codepoint_scan_skips_every_binary_suffix() {
    let dir = temp_dir("binary-suffixes-all");
    for suffix in [
        "png", "jpg", "jpeg", "gif", "ico", "webp", "pdf", "zip", "gz", "tar", "whl", "so", "dylib",
    ] {
        std::fs::write(dir.join(format!("note.{suffix}")), "a\u{2014}b").unwrap();
    }
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));

    let control = temp_dir("binary-suffixes-all-control");
    std::fs::write(control.join("note.md"), "a\u{2014}b").unwrap();
    let control_result = scan_tree(&control);
    assert_eq!(control_result.status, 1);
    assert!(control_result.stdout.contains("em dash U+2014 count 1"));
}

#[cfg(unix)]
#[test]
fn codepoint_scan_takes_a_non_unicode_root_without_panicking() {
    use std::os::unix::ffi::OsStringExt;

    // The scanner read its root through std::env::args as
    // first built, which panics on an argument that is not
    // valid Unicode, where the root is a path and stands
    // carried unconverted, the shape the command line's
    // registry path takes. DB-S1 guards `create_dir_all` on
    // filesystems such as macOS APFS that reject non UTF-8
    // directory entries on disk, skipping only the staged
    // directory while still exercising the raw OsString scan
    // root error path below.
    let dir = temp_dir("non-unicode-root");
    let odd_dir = dir.join(std::ffi::OsString::from_vec(vec![0xff]));
    if std::fs::create_dir_all(&odd_dir).is_ok() {
        std::fs::write(odd_dir.join("clean.md"), "clean").unwrap();
        let result = scan_tree(&odd_dir);
        assert_eq!(result.status, 0, "{}", result.stderr);
        assert!(result.stdout.contains("em dash U+2014 count 0"));
        assert!(!result.stderr.contains("panicked"), "{}", result.stderr);
    }
    let missing = dir.join(std::ffi::OsString::from_vec(vec![0xfe]));
    let result = scan_tree(&missing);
    assert_eq!(result.status, 2, "{}", result.stderr);
    assert!(result.stderr.contains("scan error"), "{}", result.stderr);
    assert!(!result.stderr.contains("panicked"), "{}", result.stderr);
}

#[cfg(unix)]
#[test]
fn codepoint_scan_does_not_descend_into_a_symlinked_directory() {
    // The module doc names the walk's non descent into a
    // linked directory as a limit, and collect performs it
    // by judging each entry by its own file type. A form
    // that judged directories by the target would descend
    // into the link and count the dashes beneath it, and no
    // pin staged a link. This pin stages a directory outside
    // the scan root holding one em dash, with a symlink to
    // that directory standing inside the root beside a clean
    // file, and asserts the root drive answers clean while
    // the control drive of the outside directory itself
    // counts the dash, so the zero is the non descent's work
    // and not an unreadable staging.
    let outside = temp_dir("symlink-outside");
    std::fs::write(outside.join("note.md"), "a\u{2014}b").unwrap();
    let dir = temp_dir("symlink-root");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked")).unwrap();
    let result = scan_tree(&dir);
    assert_eq!(result.status, 0, "{}", result.stderr);
    assert!(result.stdout.contains("em dash U+2014 count 0"));
    assert!(result.stdout.contains("en dash U+2013 count 0"));
    let control = scan_tree(&outside);
    assert_eq!(control.status, 1);
    assert!(control.stdout.contains("em dash U+2014 count 1"));
}

#[cfg(unix)]
#[test]
fn codepoint_scan_scans_a_file_whose_name_is_not_valid_utf8() {
    use std::os::unix::ffi::OsStringExt;

    // The module doc states every file the walk reaches is
    // scanned whatever its name, and the walk pushes the
    // files it reaches by path without consulting their
    // names. The one name conversion in the walk judges the
    // directories alone, for the excluded names test. A form
    // that carried that conversion to the files, skipping an
    // entry whose name does not convert cleanly, would pass
    // every pin standing, because every staged file inside a
    // tree carries a plain ASCII name. This pin stages a file
    // whose name carries a 0xFF byte holding one em dash
    // beside a clean control file. Where the filesystem
    // rejects the staged name the pin stands down, the shape
    // the non unicode root pin above carries for its staged
    // directory.
    let dir = temp_dir("non-utf8-file-name");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let odd_name = std::ffi::OsString::from_vec(b"bad\xffname.md".to_vec());
    if std::fs::write(dir.join(&odd_name), "a\u{2014}b").is_err() {
        return;
    }
    let result = scan_tree(&dir);
    assert_eq!(result.status, 1, "{}", result.stderr);
    assert!(result.stdout.contains("em dash U+2014 count 1"));
}

#[cfg(unix)]
#[test]
fn codepoint_scan_fails_loudly_on_an_unreadable_file_below_the_root() {
    use std::os::unix::fs::PermissionsExt;

    // The cannot read answer below the root, at the file read
    // seat. A form that answered a failed file read by passing
    // over the file would print the counts of what it could
    // read and pass every pin standing, because the answer
    // stands pinned only at the scan root itself. The pin
    // stages its denial by permission and probes it first,
    // attempting the denied read itself and standing down
    // where the host grants the read anyway, the shape the
    // closed stdout pin below carries for its staging. The
    // staged file holds one em dash, so the pass over form
    // would also answer at exit 1 with counts printed.
    let dir = temp_dir("unreadable-file");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let denied = dir.join("denied.md");
    std::fs::write(&denied, "a\u{2014}b").unwrap();
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&denied).is_ok() {
        std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o644)).unwrap();
        return;
    }
    let result = scan_tree(&dir);
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(result.status, 2, "{}", result.stdout);
    assert!(
        result.stderr.contains("scan error, cannot read"),
        "{}",
        result.stderr
    );
    assert!(
        result.stderr.contains(&denied.display().to_string()),
        "{}",
        result.stderr
    );
    assert!(
        !result.stdout.contains("em dash U+2014 count"),
        "{}",
        result.stdout
    );
}

#[cfg(unix)]
#[test]
fn codepoint_scan_fails_loudly_on_an_unreadable_directory_below_the_root() {
    use std::os::unix::fs::PermissionsExt;

    // The cannot read answer below the root, at the
    // subdirectory read seat. A form that answered a failed
    // subdirectory read by passing over the directory would
    // print the counts of what it could read and pass every
    // pin standing. The staging and the probe follow the
    // file pin above. The denied directory holds a dash file
    // and a clean file stands at the root, so the pass over
    // form would answer at exit 0 with the root file counted.
    let dir = temp_dir("unreadable-directory");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let denied = dir.join("sealed");
    std::fs::create_dir_all(&denied).unwrap();
    std::fs::write(denied.join("note.md"), "a\u{2014}b").unwrap();
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&denied).is_ok() {
        std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let result = scan_tree(&dir);
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(result.status, 2, "{}", result.stdout);
    assert!(
        result.stderr.contains("scan error, cannot read"),
        "{}",
        result.stderr
    );
    assert!(
        result.stderr.contains(&denied.display().to_string()),
        "{}",
        result.stderr
    );
    assert!(
        !result.stdout.contains("em dash U+2014 count"),
        "{}",
        result.stdout
    );
}

#[cfg(unix)]
#[test]
fn codepoint_scan_with_a_closed_stdout_pipe_exits_2_without_a_panic() {
    use std::process::Stdio;

    let dir = temp_dir("scan-epipe");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(&dir)
        .stdout(Stdio::from(writer))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(!stderr.contains("failed printing to stdout"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn codepoint_scan_with_an_unwritable_stdout_exits_2_without_a_panic() {
    use std::process::Stdio;

    let dir = temp_dir("scan-full");
    std::fs::write(dir.join("clean.md"), "clean").unwrap();
    let full = match std::fs::OpenOptions::new().write(true).open("/dev/full") {
        Ok(file) => file,
        Err(_) => return,
    };
    let output = Command::new(env!("CARGO_BIN_EXE_codepoint_scan"))
        .arg(&dir)
        .stdout(Stdio::from(full))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(!stderr.contains("failed printing to stdout"), "{stderr}");
}
