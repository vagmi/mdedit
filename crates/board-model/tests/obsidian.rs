//! Obsidian drawings (`obsidian.rs`): our own `*.excalidraw.md` fixtures in
//! the plugin's layout (`fixtures/obsidian/`, made by tools/excalidraw-oracle
//! `gen/obsidian.mjs`) read, written back unchanged byte for byte, and edited;
//! and lz-string against the npm package the plugin compresses with
//! (`fixtures/oracle/lz-string.json`).

use board_model::file::BoardFile;
use board_model::obsidian::{ObsidianDrawing, ObsidianError, compress, decompress, is_obsidian_drawing};
use board_model::types::Kind;
use serde_json::Value;

const COMPRESSED: &str = include_str!("fixtures/obsidian/compressed.excalidraw.md");
const PLAIN: &str = include_str!("fixtures/obsidian/plain-hidden.excalidraw.md");
const LEGACY: &str = include_str!("fixtures/obsidian/legacy.excalidraw.md");
const EMPTY: &str = include_str!("fixtures/obsidian/empty.excalidraw.md");

fn text_of<'a>(b: &'a BoardFile, id: &str) -> &'a str {
    b.elements.iter().find(|e| e.id == id).and_then(|e| e.text()).map(|t| t.original_text.as_str()).unwrap()
}

#[test]
fn lz_string_matches_npm() {
    let golden: Value = serde_json::from_str(include_str!("fixtures/oracle/lz-string.json")).unwrap();
    for c in golden["cases"].as_array().unwrap() {
        let (input, want) = (c["input"].as_str().unwrap(), c["base64"].as_str().unwrap());
        assert_eq!(compress(input).replace("\n\n", ""), want, "compressing {:?}", &input[..input.len().min(30)]);
        assert_eq!(decompress(want).as_deref(), Some(input));
    }
    // the plugin's lines: 256 characters, a blank line between
    let long = compress(&"abc".repeat(4000));
    assert!(long.split("\n\n").all(|l| l.len() <= 256) && long.split("\n\n").count() > 1);
}

#[test]
fn reads_the_layouts() {
    assert!(is_obsidian_drawing(COMPRESSED) && is_obsidian_drawing(EMPTY) && !is_obsidian_drawing("# just a note\n"));

    let d = ObsidianDrawing::parse(COMPRESSED).unwrap();
    assert!(d.compressed);
    assert_eq!(d.board.elements.len(), 4);
    assert_eq!(text_of(&d.board, "Ml4nVc7W"), "two\nlines");
    assert_eq!(d.board.elements[0].link.as_deref(), Some("[[Projects/Plan]]"));
    // the embedded image is a vault file for the host to read
    let f = &d.board.files["f1e2d3c4b5a6"];
    assert_eq!((f.path.as_deref(), f.mime_type.as_str(), f.data_url.as_deref()), (Some("attachments/logo.png"), "image/png", None));

    let p = ObsidianDrawing::parse(PLAIN).unwrap();
    assert!(!p.compressed);
    assert_eq!(text_of(&p.board, "Ef56Gh78"), "hi");

    let l = ObsidianDrawing::parse(LEGACY).unwrap();
    assert_eq!(text_of(&l.board, "Old1Old2"), "legacy");

    let e = ObsidianDrawing::parse(EMPTY).unwrap();
    assert!(e.board.elements.is_empty());

    assert_eq!(ObsidianDrawing::parse("# a note\n\nno drawing\n"), Err(ObsidianError::NoDrawing));
    assert_eq!(ObsidianDrawing::parse(&COMPRESSED.replace("N4KA", "!!!!")).map(|_| ()), Err(ObsidianError::BadCompression));
}

#[test]
fn unchanged_boards_write_the_same_bytes() {
    for md in [COMPRESSED, PLAIN, LEGACY, EMPTY] {
        let d = ObsidianDrawing::parse(md).unwrap();
        assert_eq!(d.to_markdown(&d.board), md);
    }
}

/// An edit regenerates the data: the head stays byte for byte, an unchanged
/// text keeps its raw Markdown (the wikilink), a changed one is written as its
/// text, links and embedded files stay listed, and the scene reads back.
#[test]
fn edits_regenerate_the_data() {
    for md in [COMPRESSED, PLAIN, LEGACY] {
        let d = ObsidianDrawing::parse(md).unwrap();
        let mut b = d.board.clone();
        let changed = b.elements.iter_mut().rev().find(|e| matches!(e.kind, Kind::Text(_))).unwrap();
        let id = changed.id.clone();
        if let Kind::Text(t) = &mut changed.kind { t.original_text = "edited".into(); t.text = "edited".into(); }
        changed.version += 1;
        let out = d.to_markdown(&b);
        assert_ne!(out, md);
        // everything before the data is kept
        let head_end = md.find("# Excalidraw Data").or_else(|| md.find("# Text Elements")).unwrap();
        let head = md[..head_end].trim_end_matches('\n').trim_end_matches("%%");
        assert!(out.starts_with(head), "head of {md:.60}");
        assert!(out.contains(&format!("edited ^{id}\n")), "{out}");
        let again = ObsidianDrawing::parse(&out).unwrap();
        assert_eq!(again.compressed, d.compressed);
        assert_eq!(text_of(&again.board, &id), "edited");
        assert_eq!(again.board.elements.len(), b.elements.len());
        // and it writes back unchanged from there
        assert_eq!(again.to_markdown(&again.board), out);
    }
    let d = ObsidianDrawing::parse(COMPRESSED).unwrap();
    let mut b = d.board.clone();
    if let Kind::Text(t) = &mut b.elements.iter_mut().find(|e| e.id == "Ml4nVc7W").unwrap().kind { t.original_text = "one line".into(); }
    let out = d.to_markdown(&b);
    assert!(out.contains("See [[Projects/Plan|Plan]] ^Tx8bLm3Q\n"), "the unchanged text keeps its wikilink:\n{out}");
    assert!(out.contains("## Element Links\nRk2pQ9aZ: [[Projects/Plan]]\n"));
    assert!(out.contains("## Embedded Files\nf1e2d3c4b5a6: [[attachments/logo.png]]\n"));
    // the vault file is listed, not put into the scene's files
    let again = ObsidianDrawing::parse(&out).unwrap();
    assert_eq!(again.board.files["f1e2d3c4b5a6"].path.as_deref(), Some("attachments/logo.png"));
}

#[test]
fn new_drawings() {
    let board = BoardFile::from_file(include_str!("fixtures/board/all-elements.excalidraw")).unwrap();
    let d = ObsidianDrawing::new(board.clone());
    let md = d.to_markdown(&board);
    assert!(md.starts_with("---\n\nexcalidraw-plugin: parsed\n"));
    assert!(md.contains("# Excalidraw Data\n\n## Text Elements\n") && md.contains("```compressed-json\n"));
    let back = ObsidianDrawing::parse(&md).unwrap();
    assert_eq!(back.board.elements, board.elements);
}
