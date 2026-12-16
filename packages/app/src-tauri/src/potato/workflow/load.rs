//! Folder loader: workflows/<name>/workflow.md plus samples/. No symlinks, nothing outside the folder.
use super::*;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_WORKFLOW_BYTES: u64 = 64 * 1024;
const MAX_SAMPLE_BYTES: u64 = 8 * 1024;
const MAX_SAMPLES: usize = 50;

#[derive(Clone, Debug)]
pub struct Sample {
    pub file: String,
    /// FAKE notification text.
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Loaded {
    pub folder: String,
    pub workflow: Workflow,
    /// sha256 (hex) of the exact workflow.md that was parsed.
    pub hash: String,
    pub samples: Vec<Sample>,
}

/// sha256 (hex) of a text. The switch file pins this, so any change to workflow.md needs a new switch-on.
pub fn text_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn io(path: &Path, what: &str) -> Vec<WfError> {
    vec![err(0, format!("{}: {what}", path.display()))]
}

/// Reads one file: must be a plain file (not a link), inside `root`, within the size cap.
/// The path is checked first, then opened ONCE without following links; the checks and the read use that
/// one handle, so the file cannot be swapped in between.
fn read_plain(root: &Path, path: &Path, max: u64) -> Result<String, Vec<WfError>> {
    use std::io::Read;
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(io(path, "must be a plain file, not a link or folder"));
    }
    let real = path.canonicalize().map_err(|_| io(path, "cannot be read"))?;
    if !real.starts_with(root) {
        return Err(io(path, "points outside the workflow folder"));
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT: open a link itself, never its target
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x20000); // O_NOFOLLOW (Linux value; other unixes fail the is_file check below)
    }
    let file = opts.open(&real).map_err(|_| io(path, "cannot be read"))?;
    let meta = file.metadata().map_err(|_| io(path, "cannot be read"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(io(path, "must be a plain file, not a link or folder"));
    }
    if meta.len() > max {
        return Err(io(path, &format!("is larger than {max} bytes")));
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(|_| io(path, "cannot be read"))?;
    if bytes.len() as u64 > max {
        return Err(io(path, &format!("is larger than {max} bytes")));
    }
    String::from_utf8(bytes).map_err(|_| io(path, "is not valid UTF-8 text"))
}

fn plain_dir(path: &Path) -> Result<(), Vec<WfError>> {
    let meta = fs::symlink_metadata(path).map_err(|_| io(path, "cannot be read"))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io(path, "must be a plain folder, not a link"));
    }
    Ok(())
}

/// Loads, parses and validates one workflow folder. Samples are `.md` or `.txt` only.
pub fn load_workflow_dir(dir: &Path) -> Result<Loaded, Vec<WfError>> {
    plain_dir(dir)?;
    let root: PathBuf = dir.canonicalize().map_err(|_| io(dir, "cannot be read"))?;
    let src = read_plain(&root, &dir.join("workflow.md"), MAX_WORKFLOW_BYTES)?;
    let hash = text_hash(&src);
    let workflow = parse(&src)?;
    let problems = validate(&workflow);
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut samples = Vec::new();
    let sdir = dir.join("samples");
    if fs::symlink_metadata(&sdir).is_ok() {
        plain_dir(&sdir)?;
        let mut files: Vec<_> = fs::read_dir(&sdir).map_err(|_| io(&sdir, "cannot be read"))?.filter_map(Result::ok).map(|e| e.path()).collect();
        files.sort();
        if files.len() > MAX_SAMPLES {
            return Err(io(&sdir, &format!("has more than {MAX_SAMPLES} samples")));
        }
        for f in files {
            if !matches!(f.extension().and_then(|e| e.to_str()), Some("md" | "txt")) {
                return Err(io(&f, "only .md and .txt samples are allowed"));
            }
            let text = read_plain(&root, &f, MAX_SAMPLE_BYTES)?;
            samples.push(Sample { file: f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), text });
        }
    }
    let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Loaded { folder, workflow, hash, samples })
}

/// Loads every `<template>/workflows/<name>/` and checks calls across them. Errors name the folder.
pub fn load_template(template: &Path) -> Result<Vec<Loaded>, Vec<(String, WfError)>> {
    let wdir = template.join("workflows");
    let fail = |f: &str, e: Vec<WfError>| e.into_iter().map(|e| (f.to_string(), e)).collect::<Vec<_>>();
    plain_dir(&wdir).map_err(|e| fail("workflows", e))?;
    let mut dirs: Vec<PathBuf> = fs::read_dir(&wdir).map_err(|_| fail("workflows", io(&wdir, "cannot be read")))?.filter_map(Result::ok).map(|e| e.path()).collect();
    dirs.sort();
    let (mut out, mut errs) = (Vec::new(), Vec::new());
    for d in dirs {
        let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match load_workflow_dir(&d) {
            Ok(l) => out.push(l),
            Err(e) => errs.extend(fail(&name, e)),
        }
    }
    if errs.is_empty() {
        let all: Vec<(String, &Workflow)> = out.iter().map(|l| (l.folder.clone(), &l.workflow)).collect();
        errs = validate_calls(&all);
    }
    if errs.is_empty() { Ok(out) } else { Err(errs) }
}
