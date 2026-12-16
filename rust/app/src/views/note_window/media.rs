//! NoteWindow.Media.cs: videos and voice recordings in a note.

use super::pictures::{self, show_notice};
use super::{NoteWindow, Paper};
use crate::app::App;
use crate::note_manager::NoteManager;
use crate::views::{attachment_view::WaveStrip, picture_view};
use opennote_core::image_store::VIDEO_EXTENSIONS;
use opennote_core::ui::{t, t_with};
use opennote_core::{Guid, ImageStore, PictureError};
use opennote_platform::{dialogs, voice_recorder::VoiceRecorder};
use opennote_ui::editor::Pos;
use opennote_ui::gfx::*;
use opennote_ui::widgets::{self, ButtonLook, Press};
use opennote_ui::{input, outside, post, time, Anim, Cursor, Ease, Event, WinId};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

const RECORD_TICK: &str = "recording level";
const RED: Color = Color(0xFFE5484D);

struct Capture {
    recorder: VoiceRecorder,
    path: String,
    mark: u32,
}

/// The recording that is running, and its bar.
pub struct Media {
    capture: Option<Capture>,
    #[cfg(test)]
    sample: bool,
    wave: WaveStrip,
    length: Duration,
    level: f64,
    slide: Anim,
    cancel: widgets::Button,
    done: Press,
}

impl Default for Media {
    fn default() -> Self {
        Self {
            capture: None,
            #[cfg(test)]
            sample: false,
            wave: WaveStrip::default(), length: Duration::ZERO, level: 0.0, slide: Anim::fixed(0.0),
            cancel: widgets::Button::icon('\u{E8BB}', 10.0, Color::BLACK, t("Throw the recording away")), done: Press::default(),
        }
    }
}

impl Media {
    /// The bar shows in place of the date.
    pub fn recording(&self) -> bool {
        #[cfg(test)]
        if self.sample {
            return true;
        }
        self.capture.is_some()
    }

    #[cfg(test)]
    pub(super) fn sample_bar(&mut self, paint_wave: bool) {
        self.sample = true;
        self.length = Duration::from_secs(1);
        if paint_wave {
            for i in 0..45 {
                self.level = (i % 11) as f64 / 10.0;
                self.wave.add(self.level);
            }
        }
    }

    pub(super) fn contains(&self, bar: Rect, at: Point) -> bool {
        bar.offset(0.0, self.slide.value() as f32).contains(at)
    }

    /// `RecordBar`, 46 DIPs high.
    pub fn paint(&mut self, bar: Rect, p: &Paper, c: &Canvas) {
        let bar = bar.offset(0.0, self.slide.get()).snap(c.scale());
        let ink = p.ink();
        c.fill_round(bar, 23.0, Color(if p.dark { 0x40000000 } else { 0x66FFFFFF }));
        let center = Point::new(bar.x + 23.0, bar.center().y);
        let ring = (15.0 * (1.0 + 0.42 * self.level)) as f32;
        c.fill_ellipse(center, ring, ring, Color(0x40E5484D));
        c.fill_ellipse(center, 15.0, 15.0, RED);
        c.centered("\u{E720}", &TextStyle::new(ICONS, 14.0), center, Color::WHITE);
        let clock = Text::single(&clock_text(self.length), &TextStyle::new(UI_TEXT, 12.5).weight(SEMIBOLD));
        c.text(&clock, Point::new(bar.x + 48.0, c.snap(bar.center().y - clock.size.h / 2.0)), ink);
        self.done.rect = Rect::new(bar.right() - 44.0, bar.y, 44.0, bar.h);
        self.cancel.set_rect(Rect::new(self.done.rect.x - 26.0, bar.center().y - 11.0, 26.0, 22.0));
        self.cancel.look = ButtonLook::Icon { size: 10.0, ink };
        let wave_left = bar.x + 56.0 + clock.size.w.max(30.0);
        let wave = Rect::new(wave_left, bar.y + 6.0, (self.cancel.press.rect.x - 6.0 - wave_left).max(0.0), bar.h - 12.0);
        self.wave.paint(c, wave, RED);
        self.cancel.paint(c);
        let done = self.done.rect.center();
        c.fill_ellipse(done, 15.0, 15.0, ink.fade(if self.done.hot { 1.0 } else { 0.88 }));
        c.fill_round(Rect::new(done.x - 5.0, done.y - 5.0, 10.0, 10.0), 2.0, RED);
    }
}

fn clock_text(length: Duration) -> String {
    let seconds = length.as_secs();
    let (h, m, s) = ((seconds / 3600) % 24, (seconds / 60) % 60, seconds % 60);
    if seconds >= 3600 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Mouse events for the bar's buttons: every move, leaving, a press on the bar, a release.
pub fn event(app: &mut App, id: Guid, e: &Event) -> bool {
    let m = &mut app.notes;
    let Some(w) = m.window(id).filter(|w| w.media.recording()) else { return false };
    let win = w.win;
    let discard = w.media.cancel.event(win, e);
    let keep = w.media.done.event(win, e);
    if w.media.done.hot && matches!(e, Event::MouseMove { .. }) {
        win.set_cursor(Cursor::Hand);
        win.tip(w.media.done.rect, t("Stop and add it to the note (Ctrl+Shift+R)"));
    }
    let handled = w.media.done.held || w.media.cancel.press.held || e.at().is_some_and(|p| w.media.contains(w.boxes.record_bar, p));
    if discard || keep {
        finish_recording(m, id, keep);
        true
    } else {
        handled
    }
}

pub fn stop_media(w: &mut NoteWindow) {
    for view in w.editor.attachments() {
        view.borrow_mut().stop();
    }
}

/// Copies files into the note's data folder and puts them in the text, at a place or instead of the selection.
pub fn insert_files(m: &mut NoteManager, id: Guid, files: Vec<PathBuf>, drop_at: Option<Pos>) {
    let files: VecDeque<_> = files.into_iter().filter(|f| pictures::is_attachable(f)).collect();
    if files.is_empty() {
        return;
    }
    let Some(w) = m.window(id).filter(|w| !w.editor.read_only) else { return };
    w.editor.cancel_composition();
    let sel = w.editor.selection();
    let (start, end) = drop_at.map_or((sel.start(), sel.end()), |at| (at, at));
    let mark = w.editor.add_mark(start, end);
    let win = w.win;
    let version = w.editor.document().version;
    insert_next(m, id, win, files, mark, version);
}

fn insert_next(m: &mut NoteManager, id: Guid, win: WinId, mut files: VecDeque<PathBuf>, mark: u32, version: u64) {
    let Some(file) = files.pop_front() else { return drop_mark(m, id, win, mark) };
    let picture = pictures::is_picture_file(&file);
    if !picture && std::fs::metadata(&file).is_ok_and(|info| info.len() > 50_000_000) {
        show_notice(m, id, t("Adding the video…"));
    }
    let images = m.images.clone();
    let work = std::thread::Builder::new().name("Copy note attachment".into()).spawn(move || {
        let result = if picture {
            match picture_view::save_file(&images, &file) {
                Ok(path) => Some(Ok(path)),
                Err(PictureError::File(e)) => Some(Err(e.message)),
                Err(PictureError::NotAPicture) => None,
            }
        } else {
            Some(copy_file(&images, &file))
        };
        post(move |a: &mut App| {
            let m = &mut a.notes;
            if !m.window(id).is_some_and(|w| w.win == win && !w.editor.read_only) {
                drop_mark(m, id, win, mark);
                return;
            }
            let next = match result {
                Some(Ok(path)) => insert_marked(m, id, win, mark, &path, Some(version)).zip(m.window(id).map(|w| w.editor.document().version)),
                Some(Err(reason)) => {
                    show_notice(m, id, &t_with("Couldn't add the file: {0}", &[&reason]));
                    Some((mark, version))
                }
                None => Some((mark, version)),
            };
            if let Some((next, version)) = next {
                insert_next(m, id, win, files, next, version);
            }
        });
    });
    if let Err(e) = work {
        drop_mark(m, id, win, mark);
        show_notice(m, id, &t_with("Couldn't add the file: {0}", &[&e.to_string()]));
    }
}

pub(super) fn copy_file(images: &ImageStore, file: &Path) -> Result<String, String> {
    let path = images.new_path(&pictures::extension(file)).map_err(|e| e.message)?;
    let Some(full) = images.full_path(&path) else { return Err(path) };
    let part = full.with_extension(format!("{}.part", pictures::extension(file)));
    let mut input = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(|e| e.to_string())?;
    let copy = std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    let copy = copy.and_then(|()| std::fs::rename(&part, &full));
    if let Err(e) = copy {
        let _ = std::fs::remove_file(part);
        return Err(e.to_string());
    }
    Ok(path)
}

fn drop_mark(m: &mut NoteManager, id: Guid, win: WinId, mark: u32) {
    if let Some(w) = m.window(id).filter(|w| w.win == win) {
        w.editor.drop_mark(mark);
    }
}

fn insert_marked(m: &mut NoteManager, id: Guid, win: WinId, mark: u32, path: &str, replace_version: Option<u64>) -> Option<u32> {
    let w = m.window(id).filter(|w| w.win == win)?;
    w.editor.cancel_composition();
    let range = w.editor.mark(mark);
    w.editor.drop_mark(mark);
    let (start, end) = range?;
    let replace = replace_version == Some(w.editor.document().version);
    w.editor.select(start, if replace { end } else { start });
    pictures::insert(m, id, path, None);
    super::text_changed(m, id);
    let w = m.window(id)?;
    let next = w.editor.selection().caret;
    Some(w.editor.add_mark(next, next))
}

/// The menu's "Add a video…".
pub fn choose_video(app: &mut App, id: Guid) {
    let Some(w) = app.notes.window(id).filter(|w| !w.editor.read_only) else { return };
    let win = w.win;
    let types = VIDEO_EXTENSIONS.map(|ext| format!("*.{ext}")).join(";");
    let title = t("Videos").to_owned();
    outside(
        move || dialogs::open_files(Some(win.hwnd()), &[(&title, &types)], true),
        move |a: &mut App, mut files| {
            if a.notes.window(id).is_some_and(|w| w.win == win) {
                files.retain(|file| VIDEO_EXTENSIONS.contains(&pictures::extension(file).as_str()));
                insert_files(&mut a.notes, id, files, None);
            }
        },
    );
}

/// Ctrl+Shift+R: starts recording into this note; again (or stop) adds it at the caret.
pub fn toggle_recording(app: &mut App, id: Guid) {
    let m = &mut app.notes;
    let Some(w) = m.window(id) else { return };
    if w.media.recording() {
        finish_recording(m, id, true);
        return;
    }
    if w.editor.read_only {
        return;
    }
    w.editor.cancel_composition();
    stop_media(w);
    app.speech.stop();
    let start = m.images.new_path("wav").map_err(|e| e.message).and_then(|path| {
        let full = m.images.full_path(&path).ok_or_else(|| path.clone())?;
        let pending = full.with_extension("wav.recording");
        match VoiceRecorder::start(&pending) {
            Ok(recorder) => Ok((recorder, path)),
            Err(e) => {
                let _ = std::fs::remove_file(pending);
                Err(record_problem(&e))
            }
        }
    });
    let (recorder, path) = match start {
        Ok(recording) => recording,
        Err(reason) => return show_notice(m, id, &t_with("Couldn't record: {0}", &[&reason])),
    };
    let animate = super::motion::effects_on(m);
    let Some(w) = m.window(id) else { return };
    let at = w.editor.selection().end();
    let mark = w.editor.add_mark(at, at);
    w.media.capture = Some(Capture { recorder, path, mark });
    w.media.wave.clear();
    w.media.slide = if animate { Anim::new(54.0, 0.0, 220.0, Ease::QuarticOut) } else { Anim::fixed(0.0) };
    let win = w.win;
    show_level(m, win, id);
    // Scripted input never leaves the physical microphone running.
    if input::testing() {
        time::timer((win, "test recording limit"), 1700.0, move |a: &mut App| finish_recording(&mut a.notes, id, false));
    }
}

fn record_problem(error: &opennote_platform::voice_recorder::RecordError) -> String {
    error.key().map_or_else(|| error.to_string(), |key| t(key).to_owned())
}

fn show_level(m: &mut NoteManager, win: WinId, id: Guid) {
    let Some(w) = m.window(id).filter(|w| w.win == win) else { return };
    let Some(capture) = &w.media.capture else { return };
    if capture.recorder.failed().is_some() {
        finish_recording(m, id, true);
        return;
    }
    w.media.length = capture.recorder.length();
    w.media.level = (capture.recorder.level().sqrt() * 1.25).min(1.0);
    w.media.wave.add(w.media.level);
    win.invalidate();
    time::timer((win, RECORD_TICK), 50.0, move |a: &mut App| show_level(&mut a.notes, win, id));
}

/// Stops the microphone; the recording goes into the note, or is thrown away.
pub fn finish_recording(m: &mut NoteManager, id: Guid, keep: bool) {
    let Some(w) = m.window(id) else { return };
    let Some(Capture { recorder, path, mark }) = w.media.capture.take() else { return };
    let win = w.win;
    time::cancel((win, RECORD_TICK));
    time::cancel((win, "test recording limit"));
    if w.media.cancel.press.held || w.media.done.held {
        win.release_mouse();
    }
    w.media.cancel.press = Press::default();
    w.media.done = Press::default();
    w.editor.cancel_composition();
    win.invalidate();
    let (length, failed) = recorder.finish();
    let Some(file) = m.images.full_path(&path) else { return };
    let pending = file.with_extension("wav.recording");
    if keep && length >= Duration::from_millis(300) {
        if let Err(error) = m.images.publish_recording(&path) {
            show_notice(m, id, &t_with("Couldn't add the file: {0}", &[&error.message]));
        }
        let Some(w) = m.window(id) else { return };
        let locked = w.editor.read_only;
        w.editor.read_only = false;
        if w.editor.mark(mark).is_none() {
            let at = w.editor.document().end();
            w.editor.select(at, at);
            pictures::insert(m, id, &path, None);
            super::text_changed(m, id);
        } else if let Some(next) = insert_marked(m, id, win, mark, &path, None) {
            drop_mark(m, id, win, next);
        }
        if let Some(w) = m.window(id) {
            w.editor.read_only = locked;
        }
        m.recording_added(path);
    } else {
        drop_mark(m, id, win, mark);
        let _ = std::fs::remove_file(pending);
    }
    if let Some(error) = failed {
        show_notice(m, id, &t_with("The recording stopped: {0}", &[&record_problem(&error)]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_recording_survives_cleanup_before_its_note_is_saved() {
        let data = std::env::temp_dir().join(format!("finished-recording-{}", Guid::new().to_n()));
        let images = ImageStore::new(&data);
        let path = images.new_path("wav").unwrap();
        let file = images.full_path(&path).unwrap();
        let pending = file.with_extension("wav.recording");
        let wav = [opennote_core::wave_file::header(4).as_slice(), &[1, 2, 3, 4]].concat();
        std::fs::write(&pending, &wav).unwrap();
        images.publish_recording(&path).unwrap();
        assert_eq!(images.delete_unreferenced([], &[]), 0);
        assert_eq!(std::fs::read(&file).unwrap(), wav);
        images.recording_saved(&path);
        assert_eq!(images.delete_unreferenced([], &[]), 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_failed_file_copy_keeps_the_original_selection() {
        use crate::note_manager::NewNote;
        use opennote_ui::run;
        use std::time::Instant;

        #[link(name = "kernel32")]
        unsafe extern "system" { fn SetErrorMode(mode: u32) -> u32; }
        unsafe { SetErrorMode(0x8003); }
        let data = std::env::temp_dir().join(format!("failed-attachment-{}", Guid::new().to_n()));
        run::install(App::scripted(data.clone()));
        let id = run::with(|app: &mut App| {
            let id = app.notes.create_note(NewNote { text: "keep me".into(), activate: false, ..Default::default() });
            app.notes.window(id).unwrap().editor.select_all();
            insert_files(&mut app.notes, id, vec![data.join("missing.mp4")], None);
            id
        });
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            run::pump();
            let finished = run::with(|app: &mut App| {
                let w = app.notes.window(id).unwrap();
                assert_eq!(w.editor.selected_text(), "keep me");
                w.notice.is_some()
            });
            if finished {
                break;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }
        run::with(|app: &mut App| app.notes.shutdown());
        run::pump();
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn copied_media_is_writable_and_contains_the_source_bytes() {
        let data = std::env::temp_dir().join(format!("copied-media-{}", Guid::new().to_n()));
        std::fs::create_dir(&data).unwrap();
        let source = data.join("source.mp4");
        std::fs::write(&source, b"test video bytes").unwrap();
        let mut permissions = source.metadata().unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&source, permissions).unwrap();
        let images = ImageStore::new(&data);
        let path = images.full_path(&copy_file(&images, &source).unwrap()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"test video bytes");
        assert!(!path.metadata().unwrap().permissions().readonly());
        assert_eq!(images.delete_unreferenced([], &[]), 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn elapsed_time_matches_the_recording_bar() {
        assert_eq!(clock_text(Duration::from_millis(999)), "0:00");
        assert_eq!(clock_text(Duration::from_secs(3599)), "59:59");
        assert_eq!(clock_text(Duration::from_secs(3601)), "1:00:01");
    }
}
