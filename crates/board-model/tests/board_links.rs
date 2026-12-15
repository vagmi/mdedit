//! Element links (`hyperlink.rs`, `element_link.rs`, `utils::normalize_link`):
//! upstream Excalidraw tests @ 3a317b5 translated where there are some:
//! - common/tests/url.test.tsx "normalizeLink › should sanitize links";
//! - excalidraw/tests/selection.test.tsx "shows the link popup of a lone
//!   selected element with a link, whatever was selected before"
//!   (`link_popup_for_selection`);
//! - excalidraw/tests/contextmenu.test.tsx: "copyElementLink" offered for one
//!   element and for a group (`can_create_link_from_elements`).
//!
//! The rest checks the ported geometry (`getLinkHandleFromCoords`,
//! `isPointHittingLink`, `getElementLinkAtPosition`, the popup's place and
//! auto-hide) against values worked out from upstream's formulas, and our
//! link format (`quietmd://open?…&element=`), which upstream doesn't have.
//! The pointer, the popup and opening links are the app's
//! (tools/harness/board_links.py).

mod board {
    use board_model::app_state::AppState;
    use board_model::element_link::*;
    use board_model::hyperlink::*;
    use board_model::new_element::*;
    use board_model::scene::Scene;
    use board_model::types::*;
    use board_model::utils::normalize_link;
    use board_model::viewport::{Canvas, Viewport};
    use std::collections::BTreeSet;

    fn rect(id: &str, x: f64, y: f64, w: f64, h: f64) -> Element {
        new_element(ElementType::Rectangle, ElementOpts { id: Some(id.into()), x, y, width: w, height: h, ..Default::default() })
    }
    fn linked(id: &str, x: f64, y: f64, link: &str) -> Element { let mut e = rect(id, x, y, 100., 50.); e.link = Some(link.into()); e }
    fn close(a: [f64; 4], b: [f64; 4]) -> bool { a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9) }
    fn ids(v: &[&str]) -> BTreeSet<String> { v.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn normalize_link_sanitizes() {
        // url.test.tsx
        assert!(!normalize_link("javascript://%0aalert(document.domain)").starts_with("javascript:"));
        for (i, o) in [("ola", "ola"), (" ola", "ola"), ("https://www.excalidraw.com", "https://www.excalidraw.com"), ("www.excalidraw.com", "www.excalidraw.com"),
            ("/ola", "/ola"), ("http://test", "http://test"), ("ftp://test", "ftp://test"), ("file://", "file://"), ("[test](https://test)", "[test](https://test)"),
            ("[[test]]", "[[test]]"), ("<test>", "<test>"), ("test&", "test&")] {
            assert_eq!(normalize_link(i), o, "{i}");
        }
        // and our links pass as they are
        let l = "quietmd://open?doc=d&element=Xk_9";
        assert_eq!(normalize_link(l), l);
    }

    #[test]
    fn link_icon_sits_at_the_top_right_corner() {
        // 100%: 12 px, 4 px out of the corner, centered on the `ne` handle's 8 px
        assert!(close(get_link_handle_from_coords([0., 0., 100., 50.], 0., 1.), [102., -14., 12., 12.]));
        // zoomed out: as at 100% (it doesn't shrink below its size on screen in scene units)
        assert!(close(get_link_handle_from_coords([0., 0., 100., 50.], 0., 0.5), [102., -14., 12., 12.]));
        // zoomed in: the same size on screen
        assert!(close(get_link_handle_from_coords([0., 0., 100., 50.], 0., 2.), [101., -7., 6., 6.]));
        // turned half a turn about the center: at the bottom left
        let [x, y, w, h] = get_link_handle_from_coords([0., 0., 100., 50.], std::f64::consts::PI, 1.);
        assert!(close([x, y, w, h], [-14., 52., 12., 12.]), "{x} {y}");
    }

    #[test]
    fn link_hits_the_icon_of_an_unselected_element() {
        let e = linked("a", 0., 0., "https://excalidraw.com");
        let scene = Scene::new(vec![e.clone()]);
        let mut a = AppState::default();
        assert!(is_point_hitting_link(&e, &scene, &a, [108., -8.], false, false));
        // within 4 px of it
        assert!(is_point_hitting_link(&e, &scene, &a, [117.5, -8.], false, false));
        assert!(!is_point_hitting_link(&e, &scene, &a, [119., -8.], false, false));
        // the element's body: only in view mode
        assert!(!is_point_hitting_link(&e, &scene, &a, [50., 25.], false, false));
        assert!(is_point_hitting_link(&e, &scene, &a, [50., 25.], true, false));
        assert!(!is_point_hitting_link(&e, &scene, &a, [50., 25.], true, true));
        // selected: no icon to hit
        a.selected_element_ids.insert("a".into());
        assert!(!is_point_hitting_link(&e, &scene, &a, [108., -8.], false, false));
        // no link
        let plain = rect("b", 0., 0., 100., 50.);
        assert!(!is_point_hitting_link(&plain, &scene, &AppState::default(), [108., -8.], false, false));
    }

    #[test]
    fn link_at_position_takes_the_topmost_and_skips_locked_hits() {
        let below = linked("below", 0., 0., "https://a.example");
        let above = linked("above", 0., 0., "https://b.example");
        let scene = Scene::new(vec![below.clone(), above.clone()]);
        let els = [&below, &above];
        let a = AppState::default();
        assert_eq!(get_element_link_at_position(&els, &scene, &a, [108., -8.], None, false).map(|e| e.id.as_str()), Some("above"));
        // an element hit at the point that is above both: links below it don't count
        let cover = rect("cover", 100., -20., 30., 30.);
        let scene2 = Scene::new(vec![below.clone(), above.clone(), cover.clone()]);
        let els2 = [&below, &above, &cover];
        assert_eq!(get_element_link_at_position(&els2, &scene2, &a, [108., -8.], Some(&cover), false), None);
        // a hit on one of them: that one and those above
        assert_eq!(get_element_link_at_position(&els, &scene, &a, [108., -8.], Some(&below), false).map(|e| e.id.as_str()), Some("above"));
        // a locked hit: nothing
        let mut locked = cover.clone();
        locked.locked = true;
        assert_eq!(get_element_link_at_position(&els, &scene, &a, [108., -8.], Some(&locked), false), None);
    }

    #[test]
    fn popup_floats_over_the_element_and_hides_away_from_it() {
        let e = linked("a", 0., 100., "https://excalidraw.com");
        let scene = Scene::new(vec![e.clone()]);
        let (v, c) = (Viewport { scroll_x: 10., scroll_y: 0., zoom: 1. }, Canvas { offset_left: 50., offset_top: 20., width: 1000., height: 800. });
        // centered over the top edge (scene x 50 → canvas 60), 85 above it
        assert_eq!(get_coords_for_popover(&e, &scene, v, c), [60. - POPUP_WIDTH / 2., 100. - SPACE_BOTTOM]);
        // on the element, between it and the popup, on the popup: stays
        assert!(!should_hide_link_popup(&e, &scene, v, c, [50. + 60., 20. + 125.]));
        assert!(!should_hide_link_popup(&e, &scene, v, c, [50. + 60., 20. + 60.]));
        // far below: hides
        assert!(should_hide_link_popup(&e, &scene, v, c, [50. + 60., 20. + 400.]));
    }

    #[test]
    fn context_menu_label() {
        let (plain, link) = (rect("a", 0., 0., 10., 10.), linked("b", 0., 0., "x"));
        assert_eq!(get_context_menu_label(&[&plain]), LinkLabel::Create);
        assert_eq!(get_context_menu_label(&[&link]), LinkLabel::Edit);
        assert!(can_edit_link(&[&plain]) && !can_edit_link(&[&plain, &link]));
    }

    #[test]
    fn link_popup_follows_the_selection() {
        // selection.test.tsx: "shows the link popup of a lone selected element with a link, whatever was selected before"
        let (l, o) = (linked("linked", 0., 0., "https://excalidraw.com"), rect("other", 300., 0., 10., 10.));
        let get = |id: &str| [&l, &o].into_iter().find(|e| e.id == id);
        let step = |prev: Option<LinkPopup>, from: &[&str], to: &[&str]| link_popup_for_selection(prev, &ids(from), &ids(to), get);
        assert_eq!(step(None, &[], &["linked"]), Some(LinkPopup::Info));
        assert_eq!(step(Some(LinkPopup::Info), &["linked"], &["other"]), None);
        assert_eq!(step(None, &["other"], &["linked"]), Some(LinkPopup::Info));
        assert_eq!(step(Some(LinkPopup::Info), &["linked"], &["linked", "other"]), None);
        assert_eq!(step(None, &["linked", "other"], &["linked"]), Some(LinkPopup::Info));
        assert_eq!(step(Some(LinkPopup::Info), &["linked"], &[]), None);
        // the editor stays open on the same element
        assert_eq!(step(Some(LinkPopup::Editor), &["linked"], &["linked"]), Some(LinkPopup::Editor));
    }

    #[test]
    fn what_can_be_linked() {
        // contextmenu.test.tsx: copyElementLink for one element, and for a group
        let mut a1 = rect("a1", 0., 0., 10., 10.);
        let mut a2 = rect("a2", 20., 0., 10., 10.);
        let b = rect("b", 40., 0., 10., 10.);
        assert!(can_create_link_from_elements(&[&b]));
        assert!(!can_create_link_from_elements(&[&a1, &b]));
        assert!(!can_create_link_from_elements(&[]));
        a1.group_ids = vec!["inner".into(), "g".into()];
        a2.group_ids = vec!["g".into()];
        assert!(can_create_link_from_elements(&[&a1, &a2]));
        let mut app = AppState::default();
        assert_eq!(get_link_id_and_type_from_selection(&[&b], &app), Some(LinkId::Element("b".into())));
        // no group selected: the first element's innermost one
        assert_eq!(get_link_id_and_type_from_selection(&[&a1, &a2], &app), Some(LinkId::Group("inner".into())));
        app.selected_group_ids.insert("g".into(), true);
        assert_eq!(get_link_id_and_type_from_selection(&[&a1, &a2], &app), Some(LinkId::Group("g".into())));
        assert_eq!(get_link_id_and_type_from_selection(&[&a1, &b], &app), None);
    }

    /// Upstream's link form (`defaultGetElementLinkFromSelection`,
    /// `parseElementLinkFromURL`, `isElementLink`): the board's own URL with
    /// `?element=<id>`; whether it leads into the open board is the host's
    /// call, by the link's base (upstream: the page's host).
    #[test]
    fn element_links_are_the_boards_url_and_an_id() {
        let url = element_link("mdedit://file/boards/a.excalidraw", "Xk_9-aB");
        assert_eq!(url, "mdedit://file/boards/a.excalidraw?element=Xk_9-aB");
        assert_eq!(parse_element_link(&url), Some(ElementLink { base: "mdedit://file/boards/a.excalidraw".into(), element: "Xk_9-aB".into() }));
        // an element already there is replaced; other parameters and the fragment stay
        assert_eq!(element_link("https://excalidraw.com/?a=1&element=old#json=1,2", "n w"), "https://excalidraw.com/?a=1&element=n%20w#json=1,2");
        // excalidraw.com's
        assert_eq!(parse_element_link("https://excalidraw.com/?element=Xk_9#json=1,2"), Some(ElementLink { base: "https://excalidraw.com/".into(), element: "Xk_9".into() }));
        assert_eq!(parse_element_link("http://localhost:3000/?a=1&element=a%2Db"), Some(ElementLink { base: "http://localhost:3000/?a=1".into(), element: "a-b".into() }));
        // leading into this board or not
        assert!(is_element_link("https://excalidraw.com/?element=x", "https://excalidraw.com"));
        assert!(!is_element_link("https://e.com/?element=x", "https://excalidraw.com"));
        // not links to elements
        for no in ["mdedit://file/a.excalidraw", "https://excalidraw.com/", "https://excalidraw.com/?element=", "https://e.com/#element=x", "element=x", "https://e.com/?element=a%20b"] {
            assert_eq!(parse_element_link(no), None, "{no}");
        }
    }

    #[test]
    fn element_link_targets_an_element_or_a_group() {
        let mut a = rect("a", 0., 0., 10., 10.);
        let mut b = rect("b", 20., 0., 10., 10.);
        let mut gone = rect("gone", 40., 0., 10., 10.);
        a.group_ids = vec!["g".into()];
        b.group_ids = vec!["g".into()];
        gone.group_ids = vec!["g".into()];
        gone.is_deleted = true;
        let els = vec![a, b, gone];
        let of = |id: &str| get_elements_from_id(&els, id).iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        assert_eq!(of("a"), ["a"]);
        assert_eq!(of("g"), ["a", "b"]);
        assert!(of("gone").is_empty() && of("nope").is_empty());
    }
}
