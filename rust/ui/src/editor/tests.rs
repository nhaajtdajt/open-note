//! What the editor does, against what WPF's RichTextBox did with the same steps
//! (recorded by driving its own editing commands).

use super::*;
use crate::data::Effect;
use crate::event::{Event, Ime, Key, Mods};
use crate::gfx::{Canvas, Color, Size, TextStyle};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

const MONO: &str = "Consolas, Cascadia Mono, Segoe UI Symbol";

fn editor(lines: &[&str]) -> Editor {
    let mut e = Editor::new(WinId::NONE, Kind::Rich, Look::note(MONO, 13.72));
    e.set_rect(Rect::new(0.0, 0.0, 400.0, 300.0));
    e.load(&lines.join("\r\n"), |_| None);
    e.set_focus(true);
    e
}

struct Picture(Size);

impl Attachment for Picture {
    fn markup(&self) -> String {
        "![image](x)".into()
    }
    fn file(&self) -> Option<PathBuf> {
        None
    }
    fn size(&self, width: f32, _: f32) -> Size {
        Size::new(self.0.w.min(width), self.0.h)
    }
    fn paint(&self, _: &Canvas, _: Rect, _: bool, _: Color) {}
}

fn with_picture() -> Editor {
    let mut e = editor(&[]);
    let path = "images/0123456789abcdef0123456789abcdef.png";
    e.load(&format!("abc\r\n![image]({path})\r\ndef"), |_| Some(Rc::new(RefCell::new(Picture(Size::new(50.0, 30.0))))));
    e
}

#[test]
fn appending_markup_preserves_insertion_marks() {
    let mut e = editor(&["before", ""]);
    let at = Pos::new(0, 3);
    let selection_end = Pos::new(0, 6);
    let mark = e.add_mark(at, at);
    let range = e.add_mark(at, selection_end);
    e.reload_markup("before\r\nfrom agent", |_| None);
    assert_eq!(e.mark(mark), Some((at, at)));
    assert_eq!(e.mark(range), Some((at, selection_end)));
}

#[test]
fn pasting_note_markup_keeps_caption_and_attachment_in_order() {
    let mut e = editor(&[""]);
    let path = "images/0123456789abcdef0123456789abcdef.png";
    e.paste_markup(&format!("**before**\r\n![image]({path})\r\nafter"), |_| {
        Some(Rc::new(RefCell::new(Picture(Size::new(50.0, 30.0)))))
    });
    assert_eq!(e.markup(), "**before**\r\n![image](x)\r\nafter");
}

#[test]
fn cancelling_ime_restores_the_selected_attachment() {
    let mut e = with_picture();
    for (a, b) in [(Pos::new(1, 0), Pos::new(1, 1)), (Pos::new(0, 1), Pos::new(2, 2))] {
        e.select(a, b);
        let before = e.markup();
        e.event(&Event::Ime(Ime::Compose { text: "仮".into(), caret: 1 }));
        assert!(!e.take_changed());
        e.event(&Event::Ime(Ime::End));
        assert_eq!(e.markup(), before);
        assert_eq!((e.selection().start(), e.selection().end()), (a, b));
    }
    e.event(&Event::Ime(Ime::Compose { text: "仮".into(), caret: 1 }));
    e.event(&Event::Ime(Ime::Commit("確".into())));
    assert!(!e.markup().contains("![image]"));
    assert!(e.markup().contains('確'));
}

fn press(e: &mut Editor, key: Key, mods: Mods) {
    e.event(&Event::KeyDown { key, mods, repeat: false });
}

fn keys(e: &mut Editor, key: Key, times: usize) {
    (0..times).for_each(|_| press(e, key, Mods::NONE));
}

fn typed(e: &mut Editor, text: &str) {
    text.chars().for_each(|c| drop(e.event(&Event::Char(c))));
}

/// Offset in the text, a line break counting one.
fn offset(e: &Editor, p: Pos) -> usize {
    e.doc.lines()[..p.line].iter().map(|l| l.len() + 1).sum::<usize>() + p.at
}

fn pos(e: &Editor, mut offset: usize) -> Pos {
    for (i, l) in e.doc.lines().iter().enumerate() {
        if offset <= l.len() {
            return Pos::new(i, offset);
        }
        offset -= l.len() + 1;
    }
    e.doc.end()
}

fn caret(e: &mut Editor, at: usize) {
    let p = pos(e, at);
    e.select(p, p);
}

fn select(e: &mut Editor, a: usize, b: usize) {
    e.select(pos(e, a), pos(e, b));
}

/// "[hello :b|world] 2-2": each line's runs with their styles, and the selection.
fn state(e: &Editor) -> String {
    let mut out = String::new();
    for l in e.doc.lines() {
        out.push('[');
        let runs: Vec<_> = l
            .spans()
            .iter()
            .map(|s| format!("{}{}{}{}{}", s.text, if s.bold { ":b" } else { "" }, if s.italic { ":i" } else { "" }, if s.strike { ":s" } else { "" }, s.color.map_or(String::new(), |c| format!(":{c}"))))
            .collect();
        out += &runs.join("|");
        out.push(']');
    }
    out + &format!(" {}-{}", offset(e, e.doc.sel.start()), offset(e, e.doc.sel.end()))
}

#[test]
fn bold_takes_the_word_or_what_comes_next() {
    let mut e = editor(&["hello world"]);
    caret(&mut e, 2);
    press(&mut e, Key::of('B'), Mods::CTRL);
    assert_eq!(state(&e), "[hello :b|world] 2-2");
    typed(&mut e, "XY");
    assert_eq!(state(&e), "[heXYllo :b|world] 4-4");
    for (at, want) in [(5, "[hello|XY:b| world] 7-7"), (6, "[hello |XY:b|world] 8-8")] {
        let mut e = editor(&["hello world"]);
        caret(&mut e, at);
        press(&mut e, Key::of('B'), Mods::CTRL);
        assert_eq!(state(&e), format!("[hello world] {at}-{at}"));
        typed(&mut e, "XY");
        assert_eq!(state(&e), want);
    }
    let mut e = editor(&["hello world"]);
    caret(&mut e, 11);
    press(&mut e, Key::of('I'), Mods::CTRL);
    keys(&mut e, Key::LEFT, 1);
    keys(&mut e, Key::RIGHT, 1);
    typed(&mut e, "Z");
    assert_eq!(state(&e), "[hello worldZ] 12-12", "moving the caret forgets the choice");
}

#[test]
fn typing_looks_like_what_is_before_it() {
    let mut e = editor(&["**hello** world"]);
    caret(&mut e, 5);
    typed(&mut e, "A");
    caret(&mut e, 0);
    typed(&mut e, "B");
    assert_eq!(state(&e), "[BhelloA:b| world] 1-1");

    let mixed = |a, b, what: &dyn Fn(&mut Editor)| {
        let mut e = editor(&["hel**lo wo**rld"]);
        select(&mut e, a, b);
        what(&mut e);
        state(&e)
    };
    assert_eq!(mixed(0, 11, &|e| e.toggle_bold()), "[hello world:b] 0-11");
    assert_eq!(mixed(5, 11, &|e| e.toggle_bold()), "[hel|lo:b| world] 5-11");
    assert_eq!(mixed(2, 6, &|e| typed(e, "Q")), "[heQ|wo:b|rld] 3-3");
    assert_eq!(mixed(3, 10, &|e| typed(e, "Q")), "[hel|Q:b|d] 4-4");
    assert_eq!(mixed(8, 8, &|e| {
        keys(e, Key::ENTER, 1);
        typed(e, "new");
    }), "[hel|lo wo:b][new:b|rld] 12-12");

    let all_bold = |what: &dyn Fn(&mut Editor)| {
        let mut e = editor(&["**hello**"]);
        what(&mut e);
        typed(&mut e, "new");
        state(&e)
    };
    assert_eq!(all_bold(&|e| { caret(e, 5); keys(e, Key::ENTER, 1) }), "[hello:b][new:b] 9-9");
    assert_eq!(all_bold(&|e| { keys(e, Key::ENTER, 1); keys(e, Key::UP, 1) }), "[new:b][hello:b] 3-3");
    assert_eq!(all_bold(&|e| { e.select_all(); keys(e, Key::DELETE, 1) }), "[new] 3-3");
    assert_eq!(all_bold(&|e| { caret(e, 5); keys(e, Key::BACK, 5) }), "[new:b] 3-3");
    assert_eq!(all_bold(&|e| e.select_all()), "[new:b] 3-3");
}

#[test]
fn lines_join_and_split() {
    let done = |lines: &[&str], a, b, what: &dyn Fn(&mut Editor)| {
        let mut e = editor(lines);
        select(&mut e, a, b);
        what(&mut e);
        state(&e)
    };
    let x: &dyn Fn(&mut Editor) = &|e| typed(e, "X");
    assert_eq!(done(&["abc", "def"], 4, 4, &|e| keys(e, Key::BACK, 1)), "[abcdef] 3-3");
    assert_eq!(done(&["abc", "def"], 3, 3, &|e| keys(e, Key::DELETE, 1)), "[abcdef] 3-3");
    assert_eq!(done(&["abc", "def", "ghi"], 1, 9, x), "[aX|hi] 2-2".replace('|', ""));
    assert_eq!(done(&["abc", "def", "ghi"], 0, 4, &|e| keys(e, Key::DELETE, 1)), "[def][ghi] 0-0");
    assert_eq!(done(&["abc", "", "ghi"], 4, 4, &|e| keys(e, Key::DELETE, 1)), "[abc][ghi] 4-4");
    assert_eq!(done(&["abc", "def"], 1, 5, &|e| keys(e, Key::ENTER, 1)), "[a][ef] 2-2");
    assert_eq!(done(&["abc"], 1, 1, &|e| press(e, Key::ENTER, Mods::SHIFT)), "[a][bc] 2-2");
    assert_eq!(done(&["abc def"], 2, 2, &|e| { keys(e, Key::INSERT, 1); typed(e, "XY") }), "[abXYdef] 4-4");
    assert_eq!(done(&["abc"], 3, 3, &|e| { keys(e, Key::INSERT, 1); typed(e, "Z") }), "[abcZ] 4-4");
}

#[test]
fn the_caret_walks_as_in_wpf() {
    let walk = |lines: &[&str], a, b, steps: &[(Key, Mods)]| {
        let mut e = editor(lines);
        select(&mut e, a, b);
        steps
            .iter()
            .map(|(k, m)| {
                press(&mut e, *k, *m);
                state(&e).rsplit(' ').next().unwrap().to_string()
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (none, ctrl, shift) = (Mods::NONE, Mods::CTRL, Mods::SHIFT);
    assert_eq!(walk(&["abc", "def"], 1, 1, &[(Key::DOWN, shift), (Key::END, shift)]), "1-5 1-7");
    assert_eq!(walk(&["abc", "def"], 1, 1, &[(Key::END, shift), (Key::RIGHT, shift)]), "1-3 1-4");
    assert_eq!(walk(&["abc", "def"], 5, 5, &[(Key::UP, none), (Key::UP, none), (Key::DOWN, none), (Key::DOWN, none)]), "1-1 1-1 5-5 5-5");
    assert_eq!(walk(&["abc def", "ghi", "jkl"], 9, 9, &[(Key::UP, ctrl), (Key::UP, ctrl), (Key::DOWN, ctrl), (Key::DOWN, ctrl), (Key::DOWN, ctrl)]), "8-8 0-0 8-8 12-12 15-15");
    assert_eq!(walk(&["abc def"], 2, 5, &[(Key::LEFT, none)]), "2-2");
    assert_eq!(walk(&["abc def"], 2, 5, &[(Key::RIGHT, none)]), "5-5");
    assert_eq!(walk(&["abc def"], 2, 5, &[(Key::RIGHT, ctrl)]), "7-7");
    assert_eq!(walk(&["abc def"], 2, 5, &[(Key::LEFT, ctrl)]), "0-0");
    assert_eq!(walk(&["ab cd", "ef gh"], 0, 0, &[(Key::RIGHT, ctrl); 6]), "3-3 5-5 6-6 9-9 11-11 11-11");
    assert_eq!(walk(&["ab ", "", "  cd"], 9, 9, &[(Key::LEFT, ctrl); 5]), "7-7 5-5 4-4 3-3 0-0");
    assert_eq!(walk(&["   abc"], 4, 4, &[(Key::HOME, none), (Key::END, none)]), "0-0 6-6");
    assert_eq!(walk(&["hello world"], 11, 11, &[(Key::BACK, ctrl), (Key::BACK, ctrl)]), "6-6 0-0");
}

#[test]
fn undo_steps_are_wpfs() {
    let steps = |lines: &[&str], at, what: &dyn Fn(&mut Editor)| {
        let mut e = editor(lines);
        caret(&mut e, at);
        what(&mut e);
        let mut seen = vec![];
        let mut now = |e: &Editor| seen.push(format!("{}@{}-{}", e.text().replace("\r\n", "/"), offset(e, e.doc.sel.start()), offset(e, e.doc.sel.end())));
        while e.can_undo() {
            press(&mut e, Key::of('Z'), Mods::CTRL);
            now(&e);
        }
        while e.can_redo() {
            press(&mut e, Key::of('Y'), Mods::CTRL);
            now(&e);
        }
        seen.join(" ")
    };
    assert_eq!(steps(&[""], 0, &|e| typed(e, "a b")), "@0-0 a b@3-3");
    assert_eq!(steps(&[""], 0, &|e| { typed(e, "hi"); keys(e, Key::ENTER, 1); typed(e, "yo") }), "hi/@3-3 hi@2-2 @0-0 hi@2-2 hi/@3-3 hi/yo@5-5");
    assert_eq!(steps(&[""], 0, &|e| { typed(e, "hello"); keys(e, Key::BACK, 2); typed(e, "p") }), "hel@3-3 hell@4-4 hello@5-5 @0-0 hello@5-5 hell@4-4 hel@3-3 help@4-4");
    assert_eq!(steps(&["hello"], 1, &|e| keys(e, Key::DELETE, 2)), "hllo@1-1 hello@1-1 hllo@1-1 hlo@1-1");
    assert_eq!(steps(&[""], 0, &|e| { typed(e, "ab"); keys(e, Key::LEFT, 1); typed(e, "cd") }), "ab@1-1 @0-0 ab@2-2 acdb@3-3");
    assert_eq!(steps(&["hello"], 0, &|e| { select(e, 1, 3); typed(e, "XYZ") }), "hello@1-3 hXYZlo@4-4");
    assert_eq!(steps(&["hello"], 0, &|e| { select(e, 1, 3); keys(e, Key::DELETE, 1); typed(e, "XYZ") }), "hlo@1-1 hello@1-3 hlo@1-1 hXYZlo@4-4");
    assert_eq!(steps(&[""], 0, &|e| { typed(e, "ab"); e.toggle_bold(); typed(e, "cd") }), "ab@2-2 @0-0 ab@2-2 abcd@4-4");
    assert_eq!(steps(&[""], 0, &|e| { typed(e, "a"); keys(e, Key::TAB, 1); typed(e, "b") }), "@0-0 a\tb@3-3");
    assert_eq!(steps(&[""], 0, &|e| { typed(e, "ab"); e.paste(&DataOut::text("P").offered()); typed(e, "cd") }), "abP@3-3 ab@2-2 @0-0 ab@2-2 abP@3-3 abPcd@5-5");
    assert_eq!(steps(&["xy"], 0, &|e| { typed(e, "a"); keys(e, Key::DELETE, 1); typed(e, "b") }), "ay@1-1 axy@1-1 xy@0-0 axy@1-1 ay@1-1 aby@2-2");
    assert_eq!(steps(&["hello"], 0, &|e| { select(e, 1, 3); e.toggle_bold(); typed(e, "x") }), "hello@1-3 hello@1-3 hello@1-3 hxlo@2-2");
    assert_eq!(steps(&[""], 0, &|e| { typed(e, "abc"); e.undo(); typed(e, "d") }), "@0-0 d@1-1");

    let mut e = editor(&[""]);
    for _ in 0..150 {
        typed(&mut e, "a");
        keys(&mut e, Key::ENTER, 1);
    }
    let mut n = 0;
    while e.can_undo() {
        e.undo();
        n += 1;
    }
    assert_eq!(n, 100, "the oldest steps are forgotten");
}

#[test]
fn tab_at_a_lines_start_indents_it() {
    let mut e = editor(&["abc"]);
    let indents = |e: &Editor| (e.doc.line(0).first_indent, e.doc.line(0).indent);
    let mut seen = vec![];
    for (key, mods, times) in [(Key::TAB, Mods::NONE, 4), (Key::BACK, Mods::NONE, 5), (Key::TAB, Mods::NONE, 3), (Key::TAB, Mods::SHIFT, 3)] {
        for _ in 0..times {
            press(&mut e, key, mods);
            seen.push(indents(&e));
        }
    }
    let (t, f) = (true, false);
    assert_eq!(seen, [(t, 0), (t, 1), (t, 2), (t, 3), (f, 3), (f, 2), (f, 1), (f, 0), (f, 0), (t, 0), (t, 1), (t, 2), (f, 1), (f, 0), (f, 0)]);
    assert_eq!(e.markup(), "abc");
    select(&mut e, 1, 2);
    keys(&mut e, Key::TAB, 1);
    assert_eq!((state(&e).as_str(), indents(&e)), ("[abc] 1-2", (f, 1)));
    caret(&mut e, 2);
    keys(&mut e, Key::TAB, 1);
    assert_eq!(e.markup(), "ab\tc");
}

#[test]
fn lists() {
    let mut e = editor(&[""]);
    typed(&mut e, "/-one");
    keys(&mut e, Key::ENTER, 1);
    typed(&mut e, "two");
    assert_eq!(e.markup(), "• one\r\n• two");
    keys(&mut e, Key::ENTER, 2);
    typed(&mut e, "//- a/>b");
    assert_eq!(e.markup(), "• one\r\n• two\r\n//- a☐ b");

    let mut e = editor(&["☐ **milk**", "☑ bread {s}x{/s}"]);
    caret(&mut e, 4);
    e.toggle_checklist();
    assert_eq!(e.markup(), "☑ **milk**\r\n☑ bread {s}x{/s}", "the line through a ticked item isn't saved");
    caret(&mut e, 16);
    keys(&mut e, Key::ENTER, 1);
    typed(&mut e, "new");
    assert_eq!(e.doc.lines().last().unwrap().markup(), "☐ new");
    assert_eq!(e.doc.line(0).done_part(), Some(2..6));
    let spans = e.doc.line(1).shown_spans(0..9);
    assert_eq!(spans.iter().map(|s| (s.text.as_str(), s.strike)).collect::<Vec<_>>(), [("☑ ", false), ("bread x", true)]);

    let mut e = editor(&["{red}abc{/}"]);
    caret(&mut e, 3);
    e.toggle_checklist();
    assert_eq!(e.markup(), "{red}☐ abc{/}");
    keys(&mut e, Key::ENTER, 1);
    assert_eq!(e.markup(), "{red}☐ abc{/}\r\n{red}☐ {/}");
}

#[test]
fn strike_and_colors() {
    let mut e = editor(&["one two three"]);
    select(&mut e, 4, 7);
    press(&mut e, Key::of('B'), Mods::CTRL);
    e.toggle_strike();
    e.set_color(Some("blue"));
    assert_eq!(e.markup(), "one {s}{blue}**two**{/}{/s} three");
    assert_eq!(e.color(), Some("blue"));
    select(&mut e, 0, 7);
    assert_eq!(e.color(), None);
    e.toggle_strike();
    assert_eq!(state(&e), "[one :s|two:b:s:blue| three] 0-7");
    e.toggle_strike();
    press(&mut e, Key::SPACE, Mods::CTRL);
    assert_eq!(e.markup(), "one two three");
}

#[test]
fn pictures_are_one_big_character() {
    let mut e = with_picture();
    let at = |e: &Editor| (e.doc.sel.caret.line, e.doc.sel.caret.at, e.doc.lines().len());
    caret(&mut e, 6); // before "def"
    keys(&mut e, Key::BACK, 1);
    assert_eq!(at(&e), (1, 1, 3), "a line can't be joined to a picture");
    typed(&mut e, "x");
    assert_eq!(e.markup(), "abc\r\n![image](x)\r\nx\r\ndef");
    e.undo();
    keys(&mut e, Key::BACK, 1);
    assert_eq!(state(&e), "[abc][def] 3-3");
    assert!(!e.can_undo() && !e.can_redo(), "taking a picture out can't be undone, and the history starts again");

    let mut e = with_picture();
    caret(&mut e, 3);
    keys(&mut e, Key::DELETE, 2);
    assert_eq!(state(&e), "[abc][def] 3-3");

    let mut e = with_picture();
    select(&mut e, 1, 8);
    keys(&mut e, Key::DELETE, 1);
    assert_eq!(state(&e), "[af] 1-1");
    e.undo();
    assert_eq!(e.text(), "abc\r\ndef", "the text comes back, the picture doesn't");

    let picture = || -> Embed { Rc::new(RefCell::new(Picture(Size::new(10.0, 10.0)))) };
    let added = |at: usize| {
        let mut e = editor(&["abcd"]);
        caret(&mut e, at);
        e.insert_attachments(vec![picture(), picture()]);
        typed(&mut e, "!");
        let text = e.markup().replace("![image](x)", "#");
        e.undo();
        e.undo();
        assert_eq!(e.markup(), "abcd");
        text
    };
    assert_eq!(added(0), "#\r\n#\r\n!abcd");
    assert_eq!(added(2), "ab\r\n#\r\n#\r\n!cd");
    assert_eq!(added(4), "abcd\r\n#\r\n#\r\n!");
    let mut e = editor(&["a"]);
    e.insert_attachments(vec![picture()]);
    e.select(Pos::new(0, 0), Pos::new(0, 1));
    typed(&mut e, "/");
    assert_eq!(e.markup(), "/\r\na");
}

#[test]
fn pasting_and_copying() {
    let mut a = editor(&["x {red}**y**{/}", "☑ done", "z"]);
    a.select_all();
    let out = a.copied();
    assert_eq!(out.text.as_deref(), Some("x y\r\n☑ done\r\nz"));
    let mut b = editor(&["[]"]);
    caret(&mut b, 1);
    b.paste(&out.offered());
    assert_eq!(b.markup(), "[x {red}**y**{/}\r\n☑ done\r\nz]");
    assert_eq!(offset(&b, b.doc.sel.caret), 13);
    b.undo();
    assert_eq!(b.markup(), "[]");
    b.paste(&DataOut::text("1\n2\r\n3").offered());
    assert_eq!(b.markup(), "[1\r\n2\r\n3]");

    let mut line = Editor::new(WinId::NONE, Kind::Line, Look::plain(TextStyle::new("Segoe UI", 12.0)));
    line.set_focus(true);
    line.max_len = 4;
    line.paste(&DataOut::text("ab\r\ncd").offered());
    typed(&mut line, "xyz");
    assert_eq!(line.text(), "abxy");
    assert!(!line.event(&Event::KeyDown { key: Key::ENTER, mods: Mods::NONE, repeat: false }).handled());
}

#[test]
fn marks_move_with_the_text() {
    let mut e = editor(&["one two three"]);
    let m = e.add_mark(Pos::new(0, 4), Pos::new(0, 7));
    caret(&mut e, 0);
    typed(&mut e, "ab");
    keys(&mut e, Key::ENTER, 1);
    let (a, b) = e.mark(m).unwrap();
    assert_eq!(e.doc.text_in(a, b), "two");
    e.replace(a, b, "2\r\n2");
    assert_eq!(e.markup(), "ab\r\none 2\r\n2 three");
}

#[test]
fn input_methods_compose_in_place() {
    let mut e = editor(&["ab"]);
    caret(&mut e, 1);
    let ime = |e: &mut Editor, i: Ime| drop(e.event(&Event::Ime(i)));
    for text in ["t", "ti", "tiê", "tiế"] {
        ime(&mut e, Ime::Compose { text: text.into(), caret: text.encode_utf16().count() });
        assert_eq!(e.text(), format!("a{text}b"));
        assert!(!e.take_changed(), "preedit is never saved");
    }
    ime(&mut e, Ime::Commit("tiếng".into()));
    ime(&mut e, Ime::End);
    assert_eq!(state(&e), "[atiếngb] 6-6");
    e.undo();
    assert_eq!((e.text().as_str(), e.can_undo()), ("ab", false));
    e.take_changed();
    e.select_all();
    ime(&mut e, Ime::Compose { text: "x".into(), caret: 1 });
    ime(&mut e, Ime::Compose { text: "".into(), caret: 0 });
    ime(&mut e, Ime::End);
    assert_eq!(e.text(), "ab");
    assert_eq!(e.selected_text(), "ab");
    assert!(!e.can_undo());
    assert!(e.can_redo());

    caret(&mut e, 1);
    ime(&mut e, Ime::Compose { text: "x".into(), caret: 0 });
    typed(&mut e, "B");
    ime(&mut e, Ime::End);
    assert_eq!(e.text(), "aBb");
}

/// UniKey and EVKey: Backspaces, then the new letters as characters.
#[test]
fn vietnamese_keyboards_that_retype() {
    let mut e = editor(&[""]);
    for (back, text) in [(0, "v"), (0, "i"), (0, "e"), (1, "ê"), (0, "t"), (2, "ệt")] {
        keys(&mut e, Key::BACK, back);
        typed(&mut e, text);
    }
    assert_eq!(e.text(), "việt");
}

#[test]
fn dragging_the_mouse_takes_whole_words() {
    let drag = |anchor: usize, clicks: u32, path: &[usize]| {
        let mut e = editor(&["hello world foo bar"]);
        e.press_at(Pos::new(0, anchor));
        path.iter()
            .map(|p| {
                e.extend_to(Pos::new(0, *p), clicks, Mods::NONE);
                format!("{}-{}", e.doc.sel.start().at, e.doc.sel.end().at)
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(drag(4, 1, &[3, 4, 5, 6, 7, 8, 12, 13, 16]), "3-4 4-4 4-5 4-6 0-12 0-12 0-12 0-16 0-16");
    assert_eq!(drag(4, 1, &[3, 5, 7, 9, 8, 7, 6, 5, 4, 3, 2]), "3-4 4-5 0-12 0-12 0-8 0-7 4-6 4-5 4-4 3-4 2-4");
    assert_eq!(drag(4, 1, &[9, 8, 9, 10, 11, 12, 13, 14, 13, 12, 13]), "0-12 0-8 0-9 0-10 0-11 0-12 0-16 0-16 0-13 0-12 0-13");
    assert_eq!(drag(16, 1, &[13, 12, 11, 7, 6, 5, 0]), "12-16 12-16 6-16 6-16 6-16 0-16 0-16");
    assert_eq!(drag(16, 1, &[9, 8, 7, 8, 9, 10, 16, 17]), "6-16 6-16 6-16 8-16 9-16 10-16 16-16 16-17");
    assert_eq!(drag(8, 1, &[7, 8, 11, 12, 13]), "7-8 8-8 8-11 8-12 6-16");
    assert_eq!(drag(8, 1, &[5, 4, 3]), "0-12 0-12 0-12");
    assert_eq!(drag(8, 2, &[9, 12, 13, 14, 8, 6, 5, 0]), "6-12 6-16 6-16 6-16 6-12 6-12 0-12 0-12");
    assert_eq!(drag(4, 1, &[14, 9, 10, 3]), "0-16 0-9 0-10 3-4");
}

#[test]
fn dropped_text_moves() {
    let mut e = editor(&["one two three"]);
    select(&mut e, 4, 8);
    let data = e.copied().offered();
    let at = |e: &mut Editor, n: usize| {
        let r = e.rect_of(Pos::new(0, n));
        Point::new(r.x, r.y + 3.0)
    };
    e.dragged = Some(e.doc.add_mark(Pos::new(0, 4), Pos::new(0, 8)));
    let end = at(&mut e, 13);
    e.drop(&data, end, Mods::NONE);
    assert_eq!(state(&e), "[one threetwo ] 9-13");
    assert_eq!(data.effect(), Effect::Copy, "the source must not delete it again");
    let start = at(&mut e, 0);
    e.drop(&DataOut::text("new ").offered(), start, Mods::NONE);
    assert_eq!(e.text(), "new one threetwo ");
}

#[test]
fn locked_text_stays_as_it_is() {
    let mut e = editor(&["☐ one two"]);
    e.read_only = true;
    typed(&mut e, "x");
    for key in [Key::BACK, Key::DELETE, Key::ENTER, Key::TAB, Key::INSERT] {
        press(&mut e, key, Mods::NONE);
    }
    e.toggle_checklist();
    e.toggle_bold();
    e.insert_spans(&[StyledSpan { text: "x".into(), ..Default::default() }]);
    select(&mut e, 2, 5);
    e.toggle_strike();
    press(&mut e, Key::DELETE, Mods::NONE);
    assert_eq!((e.markup().as_str(), e.selected_text().as_str()), ("☐ one two", "one"));
    assert!(!e.take_changed());
}

#[test]
fn spelling_stays_in_place_while_the_line_changes() {
    let mut e = editor(&["helo wrld ok"]);
    assert!(e.spelling_wanted().is_empty());
    e.show_spelling(true);
    assert_eq!(e.spelling_wanted(), ["helo wrld ok"]);
    e.set_spelling("helo wrld ok", &[0..4, 5..9]);
    assert!(e.spelling_wanted().is_empty());
    caret(&mut e, 5);
    typed(&mut e, "my ");
    assert_eq!(e.doc.line(0).wrong, [0..4], "touched");
    e.set_spelling("helo wrld ok", &[]);
    e.set_spelling("helo my wrld ok", &[0..4, 8..12]);
    caret(&mut e, 5);
    keys(&mut e, Key::DELETE, 1);
    assert_eq!(e.doc.line(0).wrong, [0..4, 7..11]);
    assert_eq!(e.misspelled_at(Pos::new(0, 9)).unwrap().2, "wrld");
}

/// Rows, and where characters stand, in WPF at 125% with the same font, size and box.
#[test]
fn rows_break_where_wpf_breaks_them() {
    let text = ["Shopping list for the week and some more words that must wrap", "☐ Milk", "☑ Bread and butter and a verylongwordthatdoesnotfitononelineatallbecauseitislong ok", "", "tiếng Việt 日本語 mixed", "end", ""];
    let rows = |fonts: &'static str, size: f32, width: f32| {
        let mut e = editor(&text);
        e.set_look(Look::note(fonts, size));
        e.set_rect(Rect::new(0.0, 0.0, width, 1000.0));
        e.refresh();
        (0..e.doc.lines().len()).map(|i| e.layout.laid(&mut e.doc, i).unwrap().rows.iter().map(|r| r.range.start).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    // 260 wide; 252 is what a scroll bar leaves of it. (The wpf box was rounded to pixels: 243.2 and 235.2 inside.)
    let want = |a: &[usize], b: &[usize]| vec![a.to_vec(), vec![0], b.to_vec(), vec![0], vec![0], vec![0], vec![0]];
    assert_eq!(rows(MONO, 13.72, 260.0), want(&[0, 31], &[0, 25, 55]));
    assert_eq!(rows(MONO, 13.72, 252.0), want(&[0, 27, 57], &[0, 25, 54]));
    assert_eq!(rows("Segoe UI Variable Text, Segoe UI, Segoe UI Symbol", 14.0, 260.0), want(&[0, 36], &[0, 25, 59]));
    assert_eq!(rows("Ink Free, Segoe Print, Segoe UI Symbol", 16.1, 260.0), want(&[0, 31, 57], &[0, 25, 57]));
}

#[test]
fn the_caret_finds_its_way_through_rows() {
    let mut e = editor(&["Shopping list for the week and some more words that must wrap", "x"]);
    e.set_rect(Rect::new(0.0, 0.0, 260.0, 300.0));
    let r = e.rect_of(Pos::new(0, 0));
    assert!((r.x - 16.0).abs() < 0.01 && (r.h - 16.063).abs() < 0.01 && (r.y - 12.01).abs() < 0.05, "{r:?}");
    caret(&mut e, 10);
    keys(&mut e, Key::END, 1);
    assert_eq!((e.doc.sel.caret.at, e.behind), (31, true));
    let end = e.caret_rect();
    keys(&mut e, Key::DOWN, 1);
    assert_eq!((e.doc.sel.caret, e.caret_rect().y > end.y), (Pos::new(0, 61), true));
    keys(&mut e, Key::DOWN, 1);
    assert_eq!(e.doc.sel.caret, Pos::new(1, 1));
    keys(&mut e, Key::UP, 2);
    assert_eq!((e.doc.sel.caret.at, e.behind), (31, true), "back in the column it came from");
    keys(&mut e, Key::HOME, 1);
    assert_eq!(e.doc.sel.caret.at, 0);

    // Every place is found again from its own point.
    for i in 0..=e.doc.line(0).len() {
        let r = e.rect_of(Pos::new(0, i));
        assert_eq!(e.position_at(Point::new(r.x + 0.1, r.y + r.h / 2.0)), Pos::new(0, i));
    }
}

#[test]
fn a_long_text_scrolls_and_narrows_for_its_bar() {
    let lines: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
    let mut e = editor(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    e.refresh();
    assert_eq!((e.view.w, e.bar.view > 0.0), (400.0 - 17.0 - 8.0, true));
    press(&mut e, Key::END, Mods::CTRL);
    assert_eq!(e.scroll.y, e.layout.height() - e.view.h);
    let c = e.caret_rect();
    assert!(c.bottom() <= e.view.bottom());
    keys(&mut e, Key::PAGE_UP, 1);
    assert_eq!(e.doc.sel.caret.line, 35);
    e.event(&Event::Wheel { at: Point::new(50.0, 50.0), notches: 1.0, horizontal: false, mods: Mods::NONE });
    press(&mut e, Key::HOME, Mods::CTRL);
    assert_eq!((e.scroll.y, e.doc.sel.caret), (0.0, Pos::default()));
    e.load("short", |_| None);
    e.refresh();
    assert_eq!((e.view.w, e.bar.view), (383.0, 0.0));
}

#[test]
fn copying_through_the_start_of_next_line_keeps_the_break_on_paste() {
    let mut source = editor(&["**caption**", "next"]);
    source.select(Pos::new(0, 0), Pos::new(1, 0));
    let mut target = editor(&["destination"]);
    target.paste(&source.copied().offered());
    assert_eq!(target.markup(), "**caption**\r\ndestination");
}

#[test]
fn a_taller_attachment_moves_the_text_below_it() {
    let mut e = editor(&[]);
    let video = Rc::new(RefCell::new(Picture(Size::new(100.0, 56.0))));
    e.load("![video](videos/0123456789abcdef0123456789abcdef.mp4)\r\nparagraph", |_| Some(video.clone()));
    let before = e.content_height();
    video.borrow_mut().0.h = 156.0;
    e.attachment_resized();
    assert!((e.content_height() - before - 100.0).abs() < 2.0);
}
