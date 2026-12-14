use opennote_core::palette;
use opennote_core::*;

#[test]
fn parses() {
    let (ctrl, alt, shift, win) =
        (HotkeyGesture::MOD_CONTROL, HotkeyGesture::MOD_ALT, HotkeyGesture::MOD_SHIFT, HotkeyGesture::MOD_WIN);
    for (text, modifiers, virtual_key) in
        [("Ctrl+Alt+N", ctrl | alt, 0x4E), ("win + shift + f5", win | shift, 0x74), ("Ctrl+Space", ctrl, 0x20), ("Alt+1", alt, 0x31)]
    {
        assert_eq!(HotkeyGesture::try_parse(text), Some(HotkeyGesture { modifiers, virtual_key }), "{text}");
    }
}

#[test]
fn rejects() {
    // "N": no modifier, it would steal a normal key
    for text in ["", "N", "Ctrl+Ctrl+N", "Hyper+N", "Ctrl+F99", "Ctrl+Alt"] {
        assert_eq!(HotkeyGesture::try_parse(text), None, "{text}");
    }
}

#[test]
fn search() {
    for (text, query, expected) in [
        ("Ghi chú họp", "ghi chu", true),
        ("Buy MILK and eggs", "eggs milk", true),
        ("Buy milk", "bread", false),
        ("anything", "  ", true),
    ] {
        assert_eq!(note_search::matches_text(text, query), expected, "{text} / {query}");
    }
}

#[test]
fn title_and_preview_skip_blank_lines() {
    let note = Note { text: "\r\n  Shopping \r\n\r\n☐ milk\r\n☐ eggs".into(), ..Default::default() };
    assert_eq!(note.title(), "Shopping");
    assert_eq!(note.preview(), "☐ milk  /  ☐ eggs");
}

#[test]
fn palette_falls_back_and_detects_dark() {
    let canary = palette::default_color();
    assert_eq!(palette::parse_rgb("not a color"), palette::parse_rgb(canary.hex));
    assert!(palette::is_dark("#3A3F47"));
    assert!(!palette::is_dark(canary.hex));
    assert_eq!(palette::strip(canary.hex), palette::parse_rgb(canary.strip_hex));
    assert_eq!(palette::mix((10, 20, 30), (255, 255, 255), 2.0), (255, 255, 255));
}
