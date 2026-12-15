//! What a link or image in a note points at.

use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};

use mdedit_core::paths;

pub(crate) mod scheme {
    pub const NOTE: &str = "mdedit://note/";
    pub const NEW: &str = "mdedit://new/";
    pub const FILE: &str = "mdedit://file/";
}

/// Characters that would end or confuse a link destination.
const PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'(')
    .add(b')')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b']')
    .add(b'\\')
    .add(b'`');

pub(crate) fn encode(s: &str) -> String {
    utf8_percent_encode(s, PATH).to_string()
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// A note in the vault (vault-relative path), optionally at a heading.
    Note {
        path: String,
        heading: Option<String>,
    },
    /// An unresolved wikilink: create a note with this name.
    NewNote { name: String },
    /// Any other file in the vault, opened with the system's default app.
    File { path: String },
    /// `http(s):` or `mailto:`, opened in the browser or mail app.
    External(String),
}

/// Classifies a clicked link in the note at `note_path`. Relative links
/// resolve against the note's folder; `/x` against the vault root. Links that
/// leave the vault or use other schemes give `None`.
pub fn classify_link(url: &str, note_path: &str) -> Option<LinkTarget> {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix(scheme::NOTE) {
        let (path, heading) = split_fragment(rest);
        return Some(LinkTarget::Note {
            path: paths::normalize(&decode(path)).ok()?,
            heading,
        });
    }
    if let Some(rest) = url.strip_prefix(scheme::NEW) {
        return Some(LinkTarget::NewNote { name: decode(rest) });
    }
    if let Some(rest) = url.strip_prefix(scheme::FILE) {
        return Some(LinkTarget::File {
            path: paths::normalize(&decode(rest)).ok()?,
        });
    }
    if let Some(scheme) = url_scheme(url) {
        return matches!(scheme.as_str(), "http" | "https" | "mailto")
            .then(|| LinkTarget::External(url.into()));
    }
    let (path, heading) = split_fragment(url);
    if path.is_empty() {
        // `#heading` within the same note.
        return Some(LinkTarget::Note {
            path: note_path.into(),
            heading,
        });
    }
    let path = resolve_relative(note_path, &decode(path))?;
    if path.to_lowercase().ends_with(".md") {
        Some(LinkTarget::Note { path, heading })
    } else {
        Some(LinkTarget::File { path })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageRef {
    /// A file in the vault.
    Vault(String),
    /// An `http(s)` image.
    Remote(String),
    /// `data:` URLs, which the renderer decodes itself.
    Data,
    /// Leaves the vault or uses an unsupported scheme.
    Invalid,
}

/// Classifies an image destination in the note at `note_path`.
pub fn classify_image(url: &str, note_path: &str) -> ImageRef {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix(scheme::FILE) {
        return paths::normalize(&decode(rest))
            .map(ImageRef::Vault)
            .unwrap_or(ImageRef::Invalid);
    }
    match url_scheme(url).as_deref() {
        Some("http" | "https") => ImageRef::Remote(url.into()),
        Some("data") => ImageRef::Data,
        Some(_) => ImageRef::Invalid,
        None => {
            let (path, _) = split_fragment(url);
            resolve_relative(note_path, &decode(path))
                .map(ImageRef::Vault)
                .unwrap_or(ImageRef::Invalid)
        }
    }
}

/// `scheme` of `scheme:...`, lowercased. Windows-style `C:` is not one.
fn url_scheme(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once(':')?;
    let valid = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then(|| scheme.to_ascii_lowercase())
}

fn split_fragment(s: &str) -> (&str, Option<String>) {
    match s.split_once('#') {
        Some((p, h)) if !h.is_empty() => (p, Some(decode(h))),
        Some((p, _)) => (p, None),
        None => (s, None),
    }
}

/// Joins `rel` onto the folder of `from`, handling `.` and `..`; `/x` is
/// relative to the vault root. `None` if it climbs out of the vault.
pub fn resolve_relative(from: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = if rel.starts_with('/') {
        Vec::new()
    } else {
        paths::parent(from)
            .split('/')
            .filter(|s| !s.is_empty())
            .collect()
    };
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    paths::normalize(&joined).ok().filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_links() {
        let from = "notes/today.md";
        assert_eq!(
            classify_link("mdedit://note/a/My%20Plan.md#Next%20steps", from),
            Some(LinkTarget::Note {
                path: "a/My Plan.md".into(),
                heading: Some("Next steps".into())
            })
        );
        assert_eq!(
            classify_link("mdedit://new/Some%20Day", from),
            Some(LinkTarget::NewNote {
                name: "Some Day".into()
            })
        );
        assert_eq!(
            classify_link("https://example.com", from),
            Some(LinkTarget::External("https://example.com".into()))
        );
        assert_eq!(classify_link("javascript:alert(1)", from), None);
        assert_eq!(
            classify_link("../ideas/Big%20one.md", from),
            Some(LinkTarget::Note {
                path: "ideas/Big one.md".into(),
                heading: None
            })
        );
        assert_eq!(
            classify_link("/root.md", from),
            Some(LinkTarget::Note {
                path: "root.md".into(),
                heading: None
            })
        );
        assert_eq!(
            classify_link("report.pdf", from),
            Some(LinkTarget::File {
                path: "notes/report.pdf".into()
            })
        );
        assert_eq!(
            classify_link("#Intro", from),
            Some(LinkTarget::Note {
                path: from.into(),
                heading: Some("Intro".into())
            })
        );
        assert_eq!(classify_link("../../outside.md", from), None);
    }

    #[test]
    fn classifies_images() {
        let from = "notes/today.md";
        assert_eq!(
            classify_image("img/cat%201.png", from),
            ImageRef::Vault("notes/img/cat 1.png".into())
        );
        assert_eq!(
            classify_image("mdedit://file/assets/cat.png", from),
            ImageRef::Vault("assets/cat.png".into())
        );
        assert_eq!(
            classify_image("https://x.org/a.png", from),
            ImageRef::Remote("https://x.org/a.png".into())
        );
        assert_eq!(
            classify_image("data:image/png;base64,AA", from),
            ImageRef::Data
        );
        assert_eq!(
            classify_image("../../../etc/passwd", from),
            ImageRef::Invalid
        );
        assert_eq!(
            classify_image("file:///etc/passwd", from),
            ImageRef::Invalid
        );
    }
}
