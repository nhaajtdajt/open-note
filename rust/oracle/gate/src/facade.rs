//! The same functions as `unit/facade/Facade.cs`, calling the port: plain values in, plain values out.
//! Used by this crate, made by rust-anything, and by the replay in `core/tests`.
#![allow(clippy::ptr_arg)]

use opennote_core::json::{double_to_string as num, serialize};
use opennote_core::motion::{self, Flight, MotionSample, ShakeDetector};
use opennote_core::screen_math::{self, PixelPoint, PixelRect};
use opennote_core::size_toggle::{self, PixelSize};
use opennote_core::text::{byte_at, len16};
use opennote_core::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

fn lang(code: &str) -> &'static Language {
    Language::find(code).unwrap_or(Language::english())
}

// ---------- InlineMarkup ----------

fn show_spans(spans: &[StyledSpan]) -> String {
    let flag = |on: bool, name: &'static str| if on { name } else { "" };
    let lines: Vec<String> = spans
        .iter()
        .map(|s| format!("{}{}{} {} {}", flag(s.bold, "b"), flag(s.italic, "i"), flag(s.strike, "s"), s.color.unwrap_or(""), s.text))
        .collect();
    lines.join("\n")
}

pub fn markup_parse(text: &str) -> String {
    show_spans(&inline_markup::parse(text))
}

pub fn markup_write(texts: &[String], styles: &[i32]) -> String {
    let spans: Vec<StyledSpan> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let style = if styles.is_empty() { 0 } else { styles[i % styles.len()] & 63 };
            let color = ((style >> 3) as usize).checked_sub(1).and_then(|c| palette::TEXT_COLORS.get(c)).map(|c| c.tag);
            StyledSpan { text: t.clone(), bold: style & 1 != 0, italic: style & 2 != 0, color, strike: style & 4 != 0 }
        })
        .collect();
    let text = inline_markup::write(&spans);
    format!("{text}\n{}", show_spans(&inline_markup::parse(&text)))
}

pub fn markup_rewrite(text: &str) -> String {
    inline_markup::write(&inline_markup::parse(text))
}

pub fn markup_strip(text: &str) -> String {
    inline_markup::strip(text).into_owned()
}

pub fn markup_from_version1(text: &str) -> String {
    inline_markup::from_version_1(text)
}

// ---------- Checklist, QuickInsert ----------

fn show_edit(edit: Option<TextEdit>) -> String {
    edit.map_or("none".into(), |e| format!("{} {} {} {}", e.start, e.length, e.caret_after, e.replacement))
}

fn caret_in(text: &str, caret: i32, beyond: usize) -> usize {
    (caret.max(0) as usize).min(len16(text) + beyond)
}

pub fn checklist_toggle(text: &str, caret: i32) -> String {
    show_edit(Some(checklist::toggle(text, caret_in(text, caret, 0))))
}

pub fn checklist_enter(text: &str, caret: i32) -> String {
    show_edit(checklist::continue_on_enter(text, caret_in(text, caret, 0), "\r\n"))
}

pub fn checklist_is_box_at(text: &str, index: i32) -> bool {
    checklist::is_box_at(text, index as isize)
}

pub fn checklist_items(text: &str) -> String {
    let items: Vec<String> =
        checklist::items(text).iter().map(|(start, end, done)| format!("{start}-{end}{}", if *done { "x" } else { "" })).collect();
    items.join(" ")
}

pub fn quick_insert_expand(text: &str, caret: i32, typed: &str) -> String {
    show_edit(quick_insert::try_expand(text, caret_in(text, caret, 1), typed))
}

// ---------- Languages and texts ----------

pub fn looks_vietnamese(text: &str) -> bool {
    language_hint::looks_vietnamese(text)
}

pub fn language_of(text: &str, native: &str, learning: &str) -> String {
    language_hint::guess(text, lang(native), lang(learning)).code.into()
}

pub fn language_guess(display: &str, format: &str) -> String {
    Language::guess(display, format).code.into()
}

pub fn ui_text(language: &str, english: &str, args: &[String]) -> String {
    // C# throws on a phrase with other braces than its blanks, which no row has; the port leaves them.
    let blanks = (0..args.len()).fold(english.to_owned(), |text, i| text.replace(&format!("{{{i}}}"), ""));
    if !args.is_empty() && blanks.contains(['{', '}']) {
        return "bad blanks".into();
    }
    ui::use_language(lang(language));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let text = if args.is_empty() { ui::t(english).to_owned() } else { ui::t_with(english, &args) };
    ui::use_language(Language::english());
    text
}

// ---------- Small things ----------

pub fn hotkey(text: &str) -> String {
    HotkeyGesture::try_parse(text).map_or("none".into(), |g| format!("{} {}", g.modifiers, g.virtual_key))
}

pub fn search_matches(text: &str, query: &str) -> bool {
    note_search::matches_text(text, query)
}

pub fn palette_of(hex: &str) -> String {
    let shade = if palette::is_dark(hex) { "dark" } else { "light" };
    format!("{:?} {shade} {:?} {:?}", palette::parse_rgb(hex), palette::strip(hex), palette::ink(hex))
}

pub fn palette_mix(from: i32, to: i32, t: f64) -> String {
    let rgb = |n: i32| ((n >> 16) as u8, (n >> 8) as u8, n as u8);
    format!("{:?}", palette::mix(rgb(from), rgb(to), if t.is_finite() { t } else { 0.0 }))
}

pub fn image_line(line: &str) -> String {
    image_store::image_line(line).map_or("none".into(), |path| format!("{} {path}", image_store::placeholder(path)))
}

pub fn image_full_path(path: &str) -> String {
    ImageStore::new(r"C:\data").full_path(path).map_or("none".into(), |p| p.display().to_string())
}

pub fn is_flower(mark: &str) -> bool {
    note_marks::is_flower(mark)
}

pub fn size_next(width: i32, height: i32, restore_width: i32, restore_height: i32) -> String {
    let size = |width: i32, height: i32| PixelSize { width: width.clamp(0, 10_000), height: height.clamp(0, 10_000) };
    let show = |s: PixelSize| format!("{} {}", s.width, s.height);
    let restore = (restore_width > 0).then(|| size(restore_width, restore_height));
    let (next, remember) = size_toggle::next(size(width, height), restore, size(355, 330));
    format!("{} {}", show(next), remember.map_or("none".into(), show))
}

pub fn on_screen(note: &[i32], areas: &[i32], min_visible: i32, top_inset: i32) -> String {
    let rect = |n: &[i32]| match *n {
        [x, y, w, h]
            if x.unsigned_abs() < 100_000 && y.unsigned_abs() < 100_000 && (1..100_000).contains(&w) && (1..100_000).contains(&h) =>
        {
            Some(PixelRect::new(x, y, w, h))
        }
        _ => None,
    };
    let all: Vec<PixelRect> = areas.chunks(4).filter_map(rect).collect();
    let Some(r) = rect(note).filter(|_| !all.is_empty()) else { return "skipped".into() };
    let show = |r: PixelRect| format!("{} {} {} {}", r.x, r.y, r.width, r.height);
    let placed = screen_math::ensure_visible(r, &all, min_visible.clamp(0, 500), top_inset.clamp(-10, 500));
    format!("{}, {}", show(placed), show(screen_math::area_for(PixelPoint { x: r.x, y: r.y }, &all)))
}

fn usable(numbers: &[f64]) -> bool {
    numbers.iter().all(|n| n.is_finite() && n.abs() < 1e9)
}

fn samples_of(numbers: &[f64]) -> Vec<MotionSample> {
    numbers.chunks_exact(3).map(|n| MotionSample { x: n[0], y: n[1], ms: n[2] as i64 }).collect()
}

pub fn throw_speed(samples: &[f64], release_ms: f64) -> String {
    if !usable(samples) || !usable(&[release_ms]) {
        return "skipped".into();
    }
    let (x, y) = motion::release_velocity(&samples_of(samples), release_ms as i64);
    format!("{} {}", num(x), num(y))
}

pub fn shake_turns(samples: &[f64], min_stroke: f64) -> String {
    if !usable(samples) || !usable(&[min_stroke]) {
        return "skipped".into();
    }
    let mut detector = ShakeDetector::new(min_stroke);
    let turns: Vec<String> = samples_of(samples)
        .iter()
        .map(|s| format!("{}{}", if detector.feed(s.x, s.y, s.ms) { "turn" } else { "" }, detector.reversals()))
        .collect();
    turns.join(" ")
}

pub fn flight_path(start: &[f64], steps: &[f64]) -> String {
    let (&[x, y, vx, vy, min_x, min_y, max_x, max_y], true) = (start, usable(start) && usable(steps)) else { return "skipped".into() };
    let mut f = Flight::new(x, y, vx, vy, min_x, min_y, max_x, max_y);
    let path: Vec<String> = steps
        .iter()
        .map(|s| {
            let moving = if f.step(s.clamp(0.0, 1.0)) { "True" } else { "False" };
            format!("{moving} {} {} {} {} {}", num(f.x), num(f.y), num(f.vx), num(f.vy), f.bounces)
        })
        .collect();
    path.join("\n")
}

// ---------- WaveFile ----------

fn bytes(numbers: &[i32]) -> Vec<u8> {
    numbers.iter().map(|&n| n as u8).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn wave_headers(data_bytes: &[i32]) -> String {
    data_bytes.iter().map(|&n| hex(&wave_file::header(n))).collect::<Vec<_>>().join(" ")
}

pub fn waveform(file: &[i32], bars: i32) -> String {
    match wave_file::read_waveform(&mut std::io::Cursor::new(bytes(file)), bars.clamp(1, 200) as usize) {
        Ok((length, heights)) => {
            format!("{} {}", length.as_nanos() / 100, heights.iter().map(|h| num(*h)).collect::<Vec<_>>().join(" "))
        }
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => e.to_string(),
        Err(_) => "cut short".into(),
    }
}

// ---------- Notes and their files ----------

/// A folder of its own, gone when dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("OpenNoteCore-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Without the ids and times made up on the spot, different every run.
fn without_new(json: &str, input: &str) -> String {
    let input = input.to_ascii_lowercase();
    let lines: Vec<String> = json
        .split("\r\n")
        .map(|line| {
            let [name, value] = line.split("\": \"").collect::<Vec<_>>()[..] else { return line.to_owned() };
            let value = value.trim_end_matches([',', '"']);
            let made = match name.trim_start() {
                "\"id" => !input.contains(value),
                "\"createdUtc" | "\"modifiedUtc" => DateTime::parse_iso(value)
                    .is_some_and(|d| d.kind == DateTimeKind::Utc && (DateTime::utc_now().ticks - d.ticks).abs() < 10 * 60 * 10_000_000),
                _ => false,
            };
            if made {
                format!("{name}\": new")
            } else {
                line.to_owned()
            }
        })
        .collect();
    lines.join("\r\n")
}

fn load(json: &str) -> Option<StoreData> {
    let dir = Folder::new();
    let mut store = NoteStore::new(&dir.0);
    std::fs::write(store.file_path(), json).unwrap();
    let data = store.load().unwrap();
    store.loaded_cleanly.then_some(data)
}

pub fn notes_file(json: &str) -> String {
    let Some(data) = load(json) else { return "damaged".into() };
    let dir = Folder::new();
    let store = NoteStore::new(&dir.0);
    match store.save(&data) {
        Ok(()) => without_new(&std::fs::read_to_string(store.file_path()).unwrap(), json),
        Err(e) => e.message,
    }
}

pub fn note_texts(json: &str) -> String {
    let Some(data) = load(json) else { return "damaged".into() };
    let notes: Vec<String> = data
        .notes
        .iter()
        .map(|n| {
            let empty = if n.is_empty() { "True" } else { "False" };
            [empty.into(), n.title(), n.preview(), note_file::suggested_name(n), note_file::to_text(n)].join("\n")
        })
        .collect();
    notes.join("\n=====\n")
}

pub fn settings_file(json: &str) -> String {
    let dir = Folder::new();
    let path = AppSettings::path_in(&dir.0);
    std::fs::write(&path, json).unwrap();
    let (mut settings, error) = AppSettings::load(&dir.0);
    error.or_else(|| settings.update(&dir.0, |_| {})).unwrap_or_else(|| std::fs::read_to_string(&path).unwrap())
}

pub fn onote_write(notes_json: &str, picture: &[i32]) -> String {
    let Some(data) = load(notes_json) else { return "damaged".into() };
    let files: Vec<String> = data
        .notes
        .iter()
        .map(|n| note_file::to_onote(n, |_| Some(bytes(picture))).map_or_else(|e| e.message, |b| String::from_utf8(b).unwrap()))
        .collect();
    files.join("\n")
}

pub fn onote_read(json: &str) -> String {
    let mut saved: Vec<String> = vec![];
    let note = note_file::from_onote(json.as_bytes(), |bytes, kind| {
        saved.push(format!("{kind} {}", hex(bytes)));
        let folder = match kind {
            "png" | "jpg" => "images",
            "wav" => "voice",
            _ => "videos",
        };
        Ok(format!("{folder}/{:032}.{kind}", saved.len()))
    });
    match note {
        Ok(note) => {
            let store = serialize(&StoreData { notes: vec![note], ..Default::default() }).unwrap();
            format!("{}\n{}", saved.join("\n"), without_new(&String::from_utf8(store).unwrap(), ""))
        }
        Err(e) => e.message,
    }
}

pub fn date_text(text: &str) -> String {
    let Some(d) = DateTime::parse_iso(text) else { return "none".into() };
    format!("{} {} {:?} {}", d.to_iso(), d.ticks, d.kind, d.to_local_time().to_minute_string())
}

pub fn tabs_after(operations: &[i32]) -> String {
    let id = |i: usize| {
        let mut id = Guid::default();
        id.0[3] = i as u8 + 1;
        id
    };
    let notes = (0..5).map(|i| Note { id: id(i), heading: (i + 1).to_string(), ..Default::default() }).collect();
    let mut data = StoreData { notes, ..Default::default() };
    let at = |n: i32| (n as u32 % 5) as usize;
    let mut log = vec![];
    for op in operations.chunks_exact(3) {
        let (note, other) = (id(at(op[1])), id(at(op[2])));
        let alone = note_tabs::tabs(&data, note).len() < 2;
        match op[0] as u32 % 7 {
            0 | 1 => note_tabs::merge(&mut data, note, other),
            2 => note_tabs::detach(&mut data, note),
            3 if !alone => note_tabs::move_to(&mut data, note, at(op[2])),
            4 => note_tabs::activate(&mut data, note),
            5 => {
                let n = &mut data.notes[at(op[1])];
                n.state = if n.state == NoteState::Visible { NoteState::Hidden } else { NoteState::Visible };
            }
            6 => note_tabs::clean(&mut data),
            _ => {}
        }
        let name = |id: Guid| data.note(id).unwrap().heading.clone();
        let windows: Vec<String> = (0..5)
            .map(|i| {
                let tabs: String = note_tabs::tabs(&data, id(i)).into_iter().map(name).collect();
                format!("{tabs}/{}", name(note_tabs::front(&data, id(i))))
            })
            .collect();
        log.push(format!("{} {}", windows.join(" "), data.groups.len()));
    }
    log.join("\n")
}

// ---------- AI ----------

pub fn ai_context_of(title: &str, before: &str) -> String {
    AiContext::build(title, before)
}

pub fn ai_message(text: &str, context: &str) -> String {
    ai_corrector::user_message(text, context)
}

pub fn ai_instructions(native: &str, learning: &str) -> String {
    ai_corrector::build_instructions(lang(native), lang(learning))
}

pub fn ai_extract(answer: &str) -> String {
    ai_corrector::extract_json_object(answer)
}

pub fn ai_verdict(word: &str) -> String {
    format!("{:?}", ai_corrector::parse_verdict(word))
}

fn show_correction(c: &Correction) -> String {
    let translated = if c.translated { "True" } else { "False" };
    let verdict = format!("{:?}", c.verdict);
    [&c.minimal, &c.natural, &c.changes, &c.your_meaning, &c.natural_meaning, &verdict, &c.comment, translated].join("\n")
}

pub fn ai_parse(gemini: bool, response: &str) -> String {
    let style = if gemini { ApiStyle::Gemini } else { ApiStyle::OpenAiChat };
    ai_corrector::parse(style, response).map_or_else(str::to_owned, |c| show_correction(&c))
}

pub struct FakeWeb<F>(pub Mutex<Vec<HttpRequest>>, pub F);

impl<F: Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Sync> HttpClient for FakeWeb<F> {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.0.lock().unwrap().push(request.clone());
        (self.1)(request)
    }
}

/// Long texts by their ends and a checksum (FNV-1a), so the recording stays small.
fn short(text: &str) -> String {
    let length = len16(text);
    if length <= 800 {
        return text.into();
    }
    let sum = text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{}…{}…{sum:016X}", &text[..byte_at(text, 200)], &text[byte_at(text, length - 500)..])
}

pub fn ai_correct(keys: &[String], models: &[String], text: &str, statuses: &[i32], body: &str) -> String {
    let count = AtomicU32::new(0);
    let web = FakeWeb(Mutex::default(), |_: &HttpRequest| {
        let i = count.fetch_add(1, Ordering::Relaxed) as usize;
        let status = if statuses.is_empty() { 200 } else { statuses[i % statuses.len()] };
        match status {
            200..=599 => Ok(HttpResponse { status: status as u32, body: body.into() }),
            _ if status % 2 == 0 => Err(HttpError::NoConnection),
            _ => Err(HttpError::Timeout),
        }
    });
    let provider = |name: &str, style, url: &str| AiProvider {
        name: name.into(),
        style,
        base_url: url.into(),
        keys: keys.into(),
        models: models.into(),
    };
    let ai = AiCorrector::new(
        [provider("Chat", ApiStyle::OpenAiChat, "https://chat.example/v1/"), provider("Gemini", ApiStyle::Gemini, AiProvider::GEMINI_URL)],
        lang("vi"),
        lang("en"),
    );
    let mut log = vec![];
    for _ in 0..2 {
        let answer = ai.correct(&web, text, "Title: t");
        for r in web.0.lock().unwrap().drain(..) {
            let headers: Vec<String> = r.headers.iter().map(|(name, value)| format!("{name}: {value}")).collect();
            log.push(format!("{} {} [{}] {}", r.method, r.url, headers.join(", "), short(&r.body.unwrap_or_default())));
        }
        log.push(answer.map_or_else(|e| e.to_string(), |c| show_correction(&c)));
    }
    log.join("\n")
}

pub fn gemini_keys(text: &str) -> Vec<String> {
    gemini_key_checker::parse_keys(text)
}

pub fn gemini_mask(key: &str) -> String {
    gemini_key_checker::mask(key)
}

// ---------- opennote-ai ----------

pub fn agent_text(text: &str) -> String {
    AgentCommands::normalize_text(text)
}

pub fn agent_run(notes_json: &str, args: &[String], style: &str, allowed: bool) -> String {
    let Some(data) = load(notes_json) else { return "damaged".into() };
    let settings = AppSettings { native_language: "vi".into(), note_style: style.into(), allow_agents: allowed, ..Default::default() };
    let mut host = FakeHost { notes: data.notes, settings, pictures: None, saved: vec![] };
    let (code, output) = AgentCommands::run(args, r"C:\nowhere", &mut host);
    let notes: Vec<String> = host.notes.iter().map(|n| format!("{} {} {}", n.heading, n.color, n.text)).collect();
    format!("{code} {output}\n=====\n{}\n{}", host.settings.note_style, notes.join("\n"))
}

/// The app, as far as opennote-ai sees it.
pub struct FakeHost {
    pub notes: Vec<Note>,
    pub settings: AppSettings,
    /// The path given to the next stored picture; None: nothing is a picture.
    pub pictures: Option<String>,
    pub saved: Vec<String>,
}

impl AgentNotes for FakeHost {
    fn notes(&self) -> &[Note] {
        &self.notes
    }
    fn settings(&self) -> &AppSettings {
        &self.settings
    }
    fn picture_path(&self, relative_path: &str) -> Option<String> {
        Some(format!(r"C:\data\{}", relative_path.replace('/', "\\")))
    }
    fn save_picture(&mut self, file: &str) -> Result<String, PictureError> {
        self.saved.push(file.into());
        self.pictures.clone().ok_or(PictureError::NotAPicture)
    }
    fn create(&mut self, heading: &str, text: &str, color: &str) -> Note {
        let mut id = Guid::default();
        (id.0[2], id.0[3]) = (0x12, 0x34);
        let note = Note { id, heading: heading.into(), text: text.into(), color: color.into(), ..Default::default() };
        self.notes.push(note.clone());
        note
    }
    fn append(&mut self, note: Guid, text: &str) {
        let note = self.notes.iter_mut().find(|n| n.id == note).unwrap();
        note.text += &format!("\r\n{text}");
    }
    fn save_style(&mut self, style: &str) -> Option<String> {
        self.settings.note_style = style.into();
        None
    }
}
