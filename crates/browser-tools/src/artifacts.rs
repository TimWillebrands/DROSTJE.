use super::{
    ArtifactPlacement, BrowserToolOperation, MAX_REMOTE_ARTIFACT, optional_string, string,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::Path,
};
use uuid::Uuid;

const MAX_INLINE_HTML: usize = 512 * 1024;
pub(super) const MAX_UPDATE: usize = 256 * 1024;

pub(super) struct FileLocation {
    pub original: String,
    pub path: String,
    pub file_url: Option<String>,
}

pub(super) fn show(
    args: &Value,
    cwd: Option<&Path>,
    remote: bool,
) -> Result<(BrowserToolOperation, Option<FileLocation>)> {
    let fields = args.as_object().context("show_artifact needs an object")?;
    if fields.contains_key("id") || fields.contains_key("data") {
        ensure!(
            fields.len() == 2 && fields.contains_key("id") && fields.contains_key("data"),
            "To update a live artifact pass only id and data. For a new page pass html or path"
        );
        let id = Uuid::parse_str(&string(args, "id")?)
            .context("Use the browser ID from show_artifact")?;
        let data = args["data"]
            .as_object()
            .context("Artifact data must be a JSON object")?;
        ensure!(
            serde_json::to_vec(data)?.len() <= MAX_UPDATE,
            "Artifact update exceeds 256 KiB"
        );
        return Ok((
            BrowserToolOperation::UpdateArtifact {
                id,
                data: data.clone(),
            },
            None,
        ));
    }
    ensure!(
        fields
            .keys()
            .all(|key| matches!(key.as_str(), "html" | "path" | "title" | "placement"))
            && fields.contains_key("html") != fields.contains_key("path"),
        "show_artifact requires exactly one of html or path, with optional title and placement"
    );
    let title = optional_string(args, "title")?;
    let placement = ArtifactPlacement::parse(args)?;
    if fields.contains_key("html") {
        let html = document(string(args, "html")?)?;
        let operation = if remote {
            BrowserToolOperation::ShowRemoteArtifact {
                name: "artifact.html".into(),
                title,
                html,
                placement,
            }
        } else {
            BrowserToolOperation::ShowArtifact {
                path: store(&html)?,
                title,
                placement,
            }
        };
        return Ok((operation, None));
    }
    let original = string(args, "path")?;
    let path = Path::new(&original);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.context("show_artifact requires an absolute path")?
            .join(path)
    };
    let path = std::fs::canonicalize(&path)
        .with_context(|| format!("Artifact file is unavailable: {}", path.display()))?;
    ensure!(
        path.is_file(),
        "Artifact path is not a regular file: {}",
        path.display()
    );
    let mut file = std::fs::File::open(&path)
        .with_context(|| format!("Artifact file is unreadable: {}", path.display()))?;
    let canonical = path
        .to_str()
        .context("Artifact path is not valid UTF-8")?
        .to_owned();
    let (operation, file_url) = if remote {
        let mut html = String::new();
        (&mut file)
            .take(MAX_REMOTE_ARTIFACT as u64 + 1)
            .read_to_string(&mut html)
            .with_context(|| format!("Artifact file is not UTF-8 text: {}", path.display()))?;
        ensure!(
            html.len() <= MAX_REMOTE_ARTIFACT,
            "Remote artifacts are one self-contained HTML file of at most 2 MiB; inline CSS, scripts and images"
        );
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("artifact.html")
            .to_owned();
        (
            BrowserToolOperation::ShowRemoteArtifact {
                name,
                title,
                html,
                placement,
            },
            None,
        )
    } else {
        let file_url = url::Url::from_file_path(&path)
            .map_err(|_| anyhow::anyhow!("Cannot convert artifact path to file URL"))?
            .to_string();
        (
            BrowserToolOperation::ShowArtifact {
                path: canonical.clone(),
                title,
                placement,
            },
            Some(file_url),
        )
    };
    Ok((
        operation,
        Some(FileLocation {
            original,
            path: canonical,
            file_url,
        }),
    ))
}

fn document(html: String) -> Result<String> {
    ensure!(
        html.len() <= MAX_INLINE_HTML,
        "Inline HTML exceeds 512 KiB. Use path for larger pages"
    );
    let start = html.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    ensure!(!start.is_empty(), "Artifact HTML cannot be empty");
    let first = start
        .split([' ', '>', '\n', '\r', '\t'])
        .next()
        .unwrap_or_default();
    if first.eq_ignore_ascii_case("<!doctype") || first.eq_ignore_ascii_case("<html") {
        return Ok(html);
    }
    let head = "<!doctype html><meta charset=utf-8>";
    if first.eq_ignore_ascii_case("<main") {
        return Ok(format!("{head}{html}"));
    }
    Ok(format!("{head}<main data-drostje-artifact>{html}</main>"))
}

fn store(html: &str) -> Result<String> {
    let path = std::env::temp_dir().join(format!("drostje-{}.html", Uuid::new_v4()));
    let path = path
        .to_str()
        .context("Temporary artifact path is not valid UTF-8")?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .context("Create temporary HTML artifact")?;
    if let Err(error) = file.write_all(html.as_bytes()) {
        let _ = std::fs::remove_file(path);
        return Err(error).context("Write temporary HTML artifact");
    }
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_and_main_elements_keep_their_own_structure() {
        for source in [
            "  <!DOCTYPE html><html></html>",
            "\u{feff}<HTML lang=en></HTML>",
        ] {
            assert_eq!(document(source.into()).unwrap(), source);
        }
        let main = document("<main data-drostje-artifact>Scope</main>".into()).unwrap();
        assert_eq!(main.matches("<main").count(), 1);
        assert!(main.contains("charset=utf-8"));
    }
}
