//! Pictures of boards embedded in notes (`![[plan.excalidraw]]`): each board
//! is painted to a PNG in the background (`board_editor::raster::board_png`,
//! the painter the render oracle checks against Excalidraw's canvas) and
//! cached under `.mdedit/cache/boards/<content hash>-<theme>.png`, so a board
//! that didn't change is never painted twice, across launches too.
//!
//! The preview asks for a board's picture on every render (`picture`): it
//! gets the cached file, or the last picture while a new one is painted (a
//! board changed on disk), or nothing until the first is ready. A finished
//! picture is announced on the channel `new` returns; the workspace repaints
//! the open notes then.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use mdedit_core::{Vault, paths};

/// Device pixels per scene unit (the preview shows pictures at most 1:1, so
/// this is sharp on a Retina display).
const SCALE: f64 = 2.;
/// The longest edge a picture gets, in pixels.
const MAX_PX: u32 = 4096;

pub struct BoardPictures {
    vault: Vault,
    cache: PathBuf,
    /// By (board path, dark).
    slots: Mutex<HashMap<(String, bool), Slot>>,
    done: async_channel::Sender<()>,
}

#[derive(Default)]
struct Slot {
    /// The file's (modified, length) the picture in `shown` was painted for.
    stamp: Option<(SystemTime, u64)>,
    shown: Option<PathBuf>,
    /// A painting is under way.
    busy: bool,
}

impl BoardPictures {
    pub fn new(vault: Vault) -> (Arc<Self>, async_channel::Receiver<()>) {
        let (tx, rx) = async_channel::unbounded();
        let cache = vault.root().join(".mdedit/cache/boards");
        let this = Self {
            vault,
            cache,
            slots: Mutex::default(),
            done: tx,
        };
        (Arc::new(this), rx)
    }

    /// The picture of the board at vault path `rel` in the light or `dark`
    /// theme, as a file: the current one, the previous one while it's
    /// painted again, or None until the first is ready.
    pub fn picture(self: &Arc<Self>, rel: &str, dark: bool) -> Option<PathBuf> {
        let abs = paths::to_abs(self.vault.root(), rel).ok()?;
        let meta = std::fs::metadata(&abs).ok()?;
        let stamp = (meta.modified().ok()?, meta.len());
        let mut slots = self.slots.lock().ok()?;
        let slot = slots.entry((rel.to_string(), dark)).or_default();
        if slot.stamp != Some(stamp) && !slot.busy {
            slot.busy = true;
            let (this, rel) = (self.clone(), rel.to_string());
            std::thread::spawn(move || {
                let made = this.paint(&rel, dark);
                if let Ok(mut slots) = this.slots.lock()
                    && let Some(slot) = slots.get_mut(&(rel.clone(), dark))
                {
                    slot.busy = false;
                    match made {
                        Ok(path) => {
                            slot.stamp = Some(stamp);
                            slot.shown = Some(path);
                        }
                        Err(err) => {
                            // not retried until the file changes
                            slot.stamp = Some(stamp);
                            eprintln!("mdedit: picture of {rel}: {err:#}");
                        }
                    }
                }
                let _ = this.done.try_send(());
            });
        }
        slot.shown.clone()
    }

    /// Paints the board into the cache (unless it's there already).
    fn paint(&self, rel: &str, dark: bool) -> anyhow::Result<PathBuf> {
        let (text, hash) = self.vault.read_note(rel)?;
        let theme = if dark { "dark" } else { "light" };
        let path = self.cache.join(format!("{hash}-{theme}.png"));
        if path.exists() {
            touch(&path);
            return Ok(path);
        }
        let file = board_model::file::BoardFile::from_file(&text)?;
        let png =
            FONTS.with(|fonts| board_editor::raster::board_png(&file, fonts, SCALE, dark, MAX_PX));
        let png = match png {
            Some(png) => png,
            // an empty board: a small clear picture
            None => board_editor::raster::empty_png(16),
        };
        std::fs::create_dir_all(&self.cache)?;
        let tmp = self.cache.join(format!(".{hash}-{theme}.png.tmp"));
        std::fs::write(&tmp, png)?;
        std::fs::rename(&tmp, &path)?;
        Ok(path)
    }

    /// Deletes cached pictures not used for `days` days.
    pub fn sweep(&self, days: u64) {
        let Ok(dir) = std::fs::read_dir(&self.cache) else {
            return;
        };
        let limit = std::time::Duration::from_secs(days * 24 * 3600);
        for entry in dir.flatten() {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > limit);
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

thread_local! {
    /// The board fonts, one set per painting thread.
    static FONTS: board_editor::fonts::FontStack = board_editor::fonts::FontStack::new();
}

/// Marks a cached picture as used (the sweep keeps it).
fn touch(path: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}
