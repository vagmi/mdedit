//! Images: pictures the host picked (the image tool), dropped or pasted,
//! and scene files dropped, after Excalidraw `App.tsx`'s
//! `onImageToolbarButtonClick`, `insertImages` and `handleAppOnDrop` (from
//! quiet-md's `tools/image.rs`). As on excalidraw.com, a picture stays in the
//! board: its `files` entry holds a data URL. As upstream's
//! `initializeImage`, an image is scaled down to `maxWidthOrHeight` (1440)
//! first (`resizeImageFile`; its id is the original's) and one still over
//! `maxFileSizeBytes` (4 MiB) is refused with a toast. Differs: a GIF keeps
//! its size (and its animation); WebP and BMP shrink to a PNG.

use crate::editor::Editor;
use board_model::clipboard::{DropContent, DroppedFile, route_drop};
use board_model::history::CaptureUpdateAction;
use board_model::image::{generate_id_from_file, get_data_url, initialize_image_element, new_image_placeholder, normalize_file_mime_type, position_elements_on_grid};
use board_model::consts::{MAX_IMAGE_FILE_SIZE_BYTES, MAX_IMAGE_WIDTH_OR_HEIGHT};
use board_model::types::{FileData, ImageStatus};

/// Files dropped on the canvas at `at` (canvas px), as (name, bytes)
/// (`handleAppOnDrop` → the model's `route_drop`): a `.excalidraw` file, or a
/// lone PNG / SVG with a scene in it, puts its elements in where it fell
/// (upstream replaces the scene with a dropped file; we add to it); images go
/// in as images.
pub fn drop_files(me: &mut Editor, files: Vec<(String, Vec<u8>)>, at: [f64; 2]) {
    let at = me.scene_point(at);
    let dropped: Vec<DroppedFile> = files.iter().map(|(n, b)| DroppedFile { name: n, mime_type: "", bytes: b }).collect();
    match route_drop(&dropped, Some(&me.scene)) {
        DropContent::Scene(s) | DropContent::SceneFile(s) => {
            me.finish_pending();
            crate::run::insert_scene(me, &s.elements, Some(&s.files), at, true);
        }
        DropContent::Images(ix) => {
            let picked = ix.into_iter().filter_map(|i| files.get(i)).map(|(n, b)| (b.clone(), ext_of(n), None)).collect();
            insert_images(me, picked, at);
        }
        DropContent::Error(_) | DropContent::Nothing => {}
    }
}

/// Pictures the host picked for the image tool, at the view's center.
pub fn insert_picked(me: &mut Editor, files: Vec<(String, Vec<u8>)>) {
    let at = crate::run::view_center(me);
    let images = files.into_iter().map(|(n, b)| (b, ext_of(&n), None)).collect();
    insert_images(me, images, at);
}

fn ext_of(name: &str) -> String { name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default() }

/// An SVG's size in px, as upstream reads it once normalized.
fn svg_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let s = board_model::image::normalize_svg(std::str::from_utf8(bytes).ok()?).ok()?;
    let attr = |n: &str| -> Option<f64> {
        let i = s.find(&format!(" {n}=\""))? + n.len() + 3;
        s[i..].split('"').next()?.trim_end_matches("px").parse().ok()
    };
    Some((attr("width")?, attr("height")?))
}

/// `insertImages`: (bytes, extension, name) laid out on a grid at `at` (scene).
pub fn insert_images(me: &mut Editor, images: Vec<(Vec<u8>, String, Option<String>)>, at: [f64; 2]) {
    me.finish_pending();
    let mut units = vec![];
    let (mut too_big, mut unreadable) = (false, false);
    for (bytes, ext, _name) in images {
        // the id is the original's, so the same picture inserted again is the same file
        let id = generate_id_from_file(&bytes);
        let (bytes, ext) = resize_image_file(bytes, ext);
        if bytes.len() > MAX_IMAGE_FILE_SIZE_BYTES { too_big = true; continue; }
        let mime = normalize_file_mime_type(&format!("x.{ext}"), "", &bytes);
        let natural = if ext == "svg" { svg_size(&bytes) }
            else { image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).map(|(w, h)| (w as f64, h as f64)) };
        if natural.is_none() { unreadable = true; continue; }
        let now = board_model::mutate::get_updated_timestamp();
        me.files.entry(id.clone()).or_insert(FileData { id: id.clone(), mime_type: mime.clone(), data_url: Some(get_data_url(&bytes, &mime)), path: None, created: now, last_retrieved: Some(now), version: None, extra: Default::default() });
        let frame = me.top_frame_at(at, &Default::default());
        let ph = new_image_placeholder(&me.app, at[0], at[1], me.grid(Default::default()), frame);
        let mut e = initialize_image_element(&ph, &id, natural, me.canvas().height, me.app.zoom);
        if let Some(i) = e.image_mut() { i.status = ImageStatus::Saved; }
        units.push(vec![e]);
    }
    if too_big {
        me.fx.toast = Some("File is too big. Maximum allowed size is 4MB.".into());
    } else if unreadable {
        me.fx.toast = Some("Couldn't insert image. Try again later...".into());
    }
    if units.is_empty() {
        me.app.active_tool = board_model::actions::update_active_tool(&me.app, board_model::app_state::ToolType::Selection);
        return;
    }
    let placed = position_elements_on_grid(&units, at[0], at[1], 50. / me.app.zoom);
    let ids: Vec<String> = placed.iter().map(|e| e.id.clone()).collect();
    me.scene.insert_elements_at_index(placed, None);
    super::selection::select_only(me, &ids, false);
    me.app.active_tool = board_model::actions::update_active_tool(&me.app, board_model::app_state::ToolType::Selection);
    me.commit(Some(CaptureUpdateAction::Immediately));
}

/// `resizeImageFile` (`maxWidthOrHeight`): a raster image with a side over
/// `MAX_IMAGE_WIDTH_OR_HEIGHT` scaled down to it, as shown (a photo's EXIF
/// orientation applied, as the re-encoded file has none); a JPEG stays a
/// JPEG (quality 92, the browsers' default), others become a PNG. An SVG, a
/// GIF, a small image or one that won't decode comes back as it was.
pub fn resize_image_file(bytes: Vec<u8>, ext: String) -> (Vec<u8>, String) {
    use image::{ImageDecoder, ImageFormat};
    let max = MAX_IMAGE_WIDTH_OR_HEIGHT as u32;
    let shrunk = (|| {
        let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok()?;
        let format = reader.format()?;
        if matches!(format, ImageFormat::Gif) { return None; }
        let (w, h) = reader.into_dimensions().ok()?;
        if w.max(h) <= max { return None; }
        let mut dec = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
        let orientation = dec.orientation().ok();
        let mut im = image::DynamicImage::from_decoder(dec).ok()?;
        if let Some(o) = orientation { im.apply_orientation(o); }
        let im = im.resize(max, max, image::imageops::FilterType::Lanczos3);
        let mut out = vec![];
        if format == ImageFormat::Jpeg {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&im.to_rgb8()).ok()?;
            Some((out, if ext.eq_ignore_ascii_case("jpeg") { ext.clone() } else { "jpg".to_string() }))
        } else {
            im.write_to(&mut std::io::Cursor::new(&mut out), ImageFormat::Png).ok()?;
            Some((out, "png".to_string()))
        }
    })();
    shrunk.unwrap_or((bytes, ext))
}

#[cfg(test)]
mod tests {
    use super::resize_image_file;

    fn encode(w: u32, h: u32, f: image::ImageFormat) -> Vec<u8> {
        let im = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])));
        let mut out = vec![];
        im.write_to(&mut std::io::Cursor::new(&mut out), f).unwrap();
        out
    }
    fn dims(b: &[u8]) -> (u32, u32) { image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().unwrap().into_dimensions().unwrap() }

    /// Upstream's `maxWidthOrHeight`: the long side to 1440, the aspect kept, the format kept for a JPEG.
    #[test]
    fn large_images_shrink_to_1440() {
        let (b, ext) = resize_image_file(encode(2880, 1000, image::ImageFormat::Png), "png".into());
        assert_eq!((dims(&b), ext.as_str()), ((1440, 500), "png"));
        let (b, ext) = resize_image_file(encode(1000, 2000, image::ImageFormat::Jpeg), "jpeg".into());
        assert_eq!((dims(&b), ext.as_str()), ((720, 1440), "jpeg"));
        assert_eq!(image::guess_format(&b).unwrap(), image::ImageFormat::Jpeg);
        // small ones, and what isn't a picture, are left as they are
        let small = encode(1440, 300, image::ImageFormat::Png);
        assert_eq!(resize_image_file(small.clone(), "png".into()), (small, "png".to_string()));
        assert_eq!(resize_image_file(b"<svg/>".to_vec(), "svg".into()), (b"<svg/>".to_vec(), "svg".to_string()));
    }
}
