//! Pictures pasted into a note. A picture on the clipboard (a screenshot,
//! an image copied in a browser) is saved next to the note as
//! `Pasted image <UTC timestamp>.<ext>`; image files copied in the Finder
//! are copied next to the note under their own names (numbered when taken),
//! or linked where they are when already in the vault. The note gets an
//! `![[…]]` embed for each, which the preview shows. Anything else (text,
//! other files) is left to the editor's own paste.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mdedit_core::{Vault, paths};

/// What a paste holds that becomes an attachment.
#[derive(Debug, Clone, PartialEq)]
pub enum Pasted {
    /// Picture data with its file extension.
    Bytes { ext: &'static str, data: Vec<u8> },
    /// A picture file on disk.
    File(PathBuf),
}

/// The picture extensions a note can show, lower-case.
const IMAGE_EXTS: [&str; 9] = [
    "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "tif", "tiff",
];

/// Whether `path` names a picture (by extension).
pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.contains(&e.to_lowercase().as_str()))
}

/// What a clipboard item holds for us: pictures, or picture files. None
/// when there is anything else to paste (text, other files): the editor
/// pastes as before.
pub fn from_clipboard(item: &gpui_kit::ClipboardItem) -> Option<Vec<Pasted>> {
    use gpui_kit::{ClipboardEntry, ImageFormat};
    let mut out = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(image) => {
                let ext = match image.format {
                    ImageFormat::Png => "png",
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Gif => "gif",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Svg => "svg",
                    ImageFormat::Bmp => "bmp",
                    ImageFormat::Tiff => "tiff",
                    #[allow(unreachable_patterns)]
                    _ => return None,
                };
                out.push(Pasted::Bytes {
                    ext,
                    data: image.bytes.clone(),
                });
            }
            ClipboardEntry::ExternalPaths(paths) => {
                for p in paths.paths() {
                    if !is_image(p) {
                        return None;
                    }
                    out.push(Pasted::File(p.clone()));
                }
            }
            // text beside a picture (a browser copies both): the picture wins
            ClipboardEntry::String(_) => {}
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Saves what was pasted for the note at `note` and returns the embeds to
/// insert, one per line.
pub fn store(
    vault: &Vault,
    note: &str,
    pasted: Vec<Pasted>,
    now: SystemTime,
) -> anyhow::Result<String> {
    let folder = paths::parent(note).to_string();
    let mut embeds = Vec::new();
    for p in pasted {
        let rel = match p {
            Pasted::Bytes { ext, data } => {
                let name = format!("Pasted image {}", timestamp(now));
                vault.create_file_bytes(&folder, Some(&name), &format!(".{ext}"), &data)?
            }
            // compared resolved (a vault or file reached through a symlink)
            Pasted::File(path) => match paths::to_rel(
                &std::fs::canonicalize(vault.root()).unwrap_or_else(|_| vault.root().to_path_buf()),
                &std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone()),
            ) {
                // already in the vault: linked where it is
                Some(rel) if !paths::is_hidden(&rel) => rel,
                _ => {
                    let data = std::fs::read(&path)?;
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| format!(".{e}"))
                        .unwrap_or_default();
                    vault.create_file_bytes(&folder, Some(stem), &ext, &data)?
                }
            },
        };
        // next to the note: its name resolves there; elsewhere: its path
        let target = if paths::parent(&rel) == folder {
            paths::file_name(&rel).to_string()
        } else {
            rel
        };
        embeds.push(format!("![[{target}]]"));
    }
    Ok(embeds.join("\n"))
}

/// `YYYYMMDDHHMMSS` in UTC.
fn timestamp(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}{m:02}{d:02}{:02}{:02}{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to (year, month, day) (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn timestamps_are_utc_calendar_time() {
        // 2026-12-15 14:05:09 UTC
        let t = UNIX_EPOCH + Duration::from_secs(1_797_343_509);
        assert_eq!(timestamp(t), "20261215140509");
        assert_eq!(timestamp(UNIX_EPOCH), "19700101000000");
    }

    #[test]
    fn stores_next_to_the_note_and_links_vault_files_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::create_dir_all(dir.path().join("notes")).unwrap();
        std::fs::create_dir_all(dir.path().join("img")).unwrap();
        std::fs::write(dir.path().join("img/in-vault.png"), b"png").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let photo = outside.path().join("Photo.JPG");
        std::fs::write(&photo, b"jpg").unwrap();
        let t = UNIX_EPOCH + Duration::from_secs(1_797_343_509);
        let pasted = vec![
            Pasted::Bytes {
                ext: "png",
                data: b"data".to_vec(),
            },
            Pasted::Bytes {
                ext: "png",
                data: b"data2".to_vec(),
            },
            Pasted::File(photo.clone()),
            Pasted::File(dir.path().join("img/in-vault.png")),
        ];
        let embeds = store(&vault, "notes/Day.md", pasted, t).unwrap();
        assert_eq!(
            embeds,
            "![[Pasted image 20261215140509.png]]\n![[Pasted image 20261215140509 1.png]]\n![[Photo.JPG]]\n![[img/in-vault.png]]"
        );
        assert_eq!(
            std::fs::read(dir.path().join("notes/Pasted image 20261215140509.png")).unwrap(),
            b"data"
        );
        assert_eq!(
            std::fs::read(dir.path().join("notes/Photo.JPG")).unwrap(),
            b"jpg"
        );
        // a second paste of the same file is numbered
        assert_eq!(
            store(&vault, "notes/Day.md", vec![Pasted::File(photo)], t).unwrap(),
            "![[Photo 1.JPG]]"
        );
    }

    #[test]
    fn only_pictures_are_taken() {
        assert!(is_image(Path::new("a/B.PNG")));
        assert!(!is_image(Path::new("a/b.pdf")));
        assert!(!is_image(Path::new("noext")));
    }
}
