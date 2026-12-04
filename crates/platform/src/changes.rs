use super::git_bounded;
use drostje_diff::{FileChange, Patch, RowKind};
use std::{
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path},
    time::{Duration, Instant},
};

const MAX_SOURCE_BYTES: usize = 128 * 1024;

pub fn working_tree_rows(root: &Path, text: &str) -> Patch {
    let mut patch = drostje_diff::parse(text);
    if text
        .lines()
        .any(|line| line == "Diff truncated at 512 KiB.")
    {
        return patch;
    }
    let Ok(root) = fs::canonicalize(root) else {
        return patch;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut sections = Vec::<String>::new();
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            sections.push(String::new());
        }
        if let Some(section) = sections.last_mut() {
            section.push_str(line);
        }
    }
    let files: Vec<_> = patch
        .rows
        .iter()
        .filter_map(|row| match &row.kind {
            RowKind::File(file) => Some((row.text.clone(), file.clone())),
            _ => None,
        })
        .collect();
    for ((path, file), section) in files.into_iter().zip(sections) {
        if Instant::now() >= deadline {
            break;
        }
        if file.binary
            || section
                .lines()
                .take_while(|line| !line.starts_with("@@"))
                .any(|line| line.ends_with(" 120000"))
            || file.fingerprint.is_none()
        {
            continue;
        }
        let before = old_source(&root, &section, &file.change);
        let after = if file.change == FileChange::Deleted {
            Some(String::new())
        } else {
            read_source(&root, Path::new(path.as_ref()))
        };
        if let (Some(before), Some(after)) = (before, after) {
            patch.compare_file(&path, &before, &after);
        }
    }
    patch
}

fn old_source(root: &Path, section: &str, change: &FileChange) -> Option<String> {
    if *change == FileChange::Added {
        return Some(String::new());
    }
    let hash = section
        .lines()
        .find_map(|line| line.strip_prefix("index "))?
        .split_once("..")?
        .0;
    if !matches!(hash.len(), 40 | 64) || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    if hash.bytes().all(|byte| byte == b'0') {
        return Some(String::new());
    }
    let (source, truncated) =
        git_bounded(root, &["cat-file", "blob", hash], MAX_SOURCE_BYTES).ok()?;
    (!truncated && !source.contains('\0')).then_some(source)
}

fn read_source(root: &Path, path: &Path) -> Option<String> {
    if path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return None;
    }
    let path = root.join(path);
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SOURCE_BYTES as u64 {
        return None;
    }
    let parent = fs::canonicalize(path.parent()?).ok()?;
    if !parent.starts_with(root) {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_SOURCE_BYTES || bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}
