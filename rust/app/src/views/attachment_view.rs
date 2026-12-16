//! Views/AttachmentView.cs: attachment paths, player drawing and the microphone's live wave.

use crate::app::App;
use crate::views::{picture_view, video_view, voice_view};
use opennote_core::{image_store, ImageStore};
use opennote_platform::media_player::{MediaEvent, MediaPlayer};
use opennote_ui::editor::Embed;
use opennote_ui::gfx::{Canvas, Color, Image, Pixels, Rect, TextStyle, ICONS, SEMIBOLD, UI_TEXT};
use opennote_ui::{post, time, Application, WinId};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::{self, mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

pub(super) const PLAY: &str = "\u{f5b0}";
pub(super) const PAUSE: &str = "\u{f8ae}";
pub(super) const MUTED: &str = "\u{e74f}";
pub(super) const SOUND: &str = "\u{e767}";
pub(super) const SELECTED: Color = Color::hex(0x3388FF);
pub(super) const BORDER: Color = Color(0x26000000);
pub(super) const BAR_STEP: f32 = 4.5;
pub(super) const BAR_WIDTH: f32 = 2.6;

pub(super) fn label(size: f32) -> TextStyle {
    TextStyle::new(UI_TEXT, size).weight(SEMIBOLD)
}

pub(super) fn icon(size: f32) -> TextStyle {
    TextStyle::new(ICONS, size)
}

pub(super) fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600 % 24, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub(super) fn fraction(position: Duration, length: Duration) -> f32 {
    if length.is_zero() { 0.0 } else { (position.as_secs_f64() / length.as_secs_f64()).clamp(0.0, 1.0) as f32 }
}

/// The view for a safe path from the note's store, even if its file is gone.
pub fn make(images: &ImageStore, relative_path: &str, win: WinId) -> Option<Embed> {
    make_for(images, relative_path, win, resized, opennote_ui::input::testing())
}

/// Also used by the standalone editor example, whose app owns its own editor.
#[doc(hidden)]
pub fn make_for<A: Application>(
    images: &ImageStore, relative_path: &str, win: WinId, resized: fn(&mut A, WinId), muted: bool,
) -> Option<Embed> {
    let full = images.full_path(relative_path)?;
    let file = File { full: std::path::absolute(&full).unwrap_or(full), relative: relative_path.into() };
    let host = Host { win, resized, muted };
    Some(if image_store::is_video(relative_path) {
        Rc::new(RefCell::new(video_view::VideoView::new(file, host)))
    } else if image_store::is_voice(relative_path) {
        Rc::new(RefCell::new(voice_view::VoiceView::new(file, host)))
    } else {
        Rc::new(RefCell::new(picture_view::PictureView::new(file, host)))
    })
}

/// Keep the text and scroll extent in sync with a frame's natural size.
pub fn resized(app: &mut App, win: WinId) {
    app.notes.attachment_resized(win);
}

/// Can Windows read it as a picture?
pub fn is_readable(file: &Path) -> bool {
    opennote_ui::gfx::decode_file(file, 1).is_ok()
}

pub(super) struct File {
    pub full: PathBuf,
    pub relative: String,
}

impl File {
    pub fn markup(&self) -> String {
        image_store::line(&self.relative)
    }
}

pub(super) struct Host<A> {
    pub win: WinId,
    resized: fn(&mut A, WinId),
    muted: bool,
}

impl<A> Copy for Host<A> {}
impl<A> Clone for Host<A> {
    fn clone(&self) -> Self { *self }
}

impl<A: Application> Host<A> {
    #[cfg(test)]
    pub(super) fn for_test() -> Self {
        Self { win: WinId::NONE, resized: |_, _| {}, muted: true }
    }

    pub fn changed(self, app: &mut A, size: bool) {
        if size {
            (self.resized)(app, self.win);
        }
        self.win.invalidate();
    }

    pub fn deliver<T: 'static, R: Send + 'static>(
        self, id: u64, result: R, apply: impl FnOnce(&mut T, R) -> bool + Send + 'static,
    ) {
        post(move |app: &mut A| {
            if let Some(view) = find::<T>(id) {
                let size = apply(&mut view.borrow_mut(), result);
                self.changed(app, size);
            }
        });
    }
}

type AudiblePlayer = (WinId, u64, Weak<RefCell<Playing>>);

thread_local! {
    static NEXT_ID: Cell<u64> = const { Cell::new(0) };
    static VIEWS: RefCell<HashMap<u64, Weak<dyn Any>>> = RefCell::new(HashMap::new());
    static AUDIBLE: RefCell<Option<AudiblePlayer>> = const { RefCell::new(None) };
}

type PreviewJob = Box<dyn FnOnce() + Send>;

#[derive(Clone, Copy)]
pub(super) enum Preview { Picture, Video, Voice }

fn preview_queue(kind: Preview) -> Option<&'static mpsc::Sender<PreviewJob>> {
    static PICTURES: OnceLock<Option<mpsc::Sender<PreviewJob>>> = OnceLock::new();
    static VIDEOS: OnceLock<Option<mpsc::Sender<PreviewJob>>> = OnceLock::new();
    static VOICES: OnceLock<Option<mpsc::Sender<PreviewJob>>> = OnceLock::new();
    let (queue, workers) = match kind {
        Preview::Picture => (&PICTURES, 1),
        Preview::Video => (&VIDEOS, 2),
        Preview::Voice => (&VOICES, 1),
    };
    queue.get_or_init(|| {
        let (send, receive) = mpsc::channel::<PreviewJob>();
        let receive = Arc::new(Mutex::new(receive));
        let workers = (0..workers).filter(|_| {
            let receive = receive.clone();
            std::thread::Builder::new().name("Attachment preview".into()).spawn(move || loop {
                let next = receive.lock().unwrap().recv();
                let Ok(job) = next else { break };
                job();
            }).is_ok()
        }).count();
        (workers > 0).then_some(send)
    }).as_ref()
}

/// Only its id crosses threads. A pending result doesn't keep a deleted attachment alive.
pub(super) struct Live<T> {
    pub id: u64,
    pub state: Rc<RefCell<T>>,
    preview: Arc<()>,
}

fn next_id() -> u64 {
    NEXT_ID.with(|id| id.replace(id.get() + 1))
}

impl<T: 'static> Live<T> {
    pub fn new(state: T) -> Self {
        let id = next_id();
        let state = Rc::new(RefCell::new(state));
        let erased: Rc<dyn Any> = state.clone();
        VIEWS.with(|views| views.borrow_mut().insert(id, Rc::downgrade(&erased)));
        Self { id, state, preview: Arc::default() }
    }

    pub fn queue_preview(&self, kind: Preview, run: impl FnOnce(u64) + Send + 'static) -> bool {
        let Some(queue) = preview_queue(kind) else { return false };
        let alive: sync::Weak<()> = Arc::downgrade(&self.preview);
        let id = self.id;
        queue.send(Box::new(move || {
            if alive.strong_count() > 0 {
                run(id);
            }
        })).is_ok()
    }
}

impl<T> Drop for Live<T> {
    fn drop(&mut self) {
        let _ = VIEWS.try_with(|views| views.borrow_mut().remove(&self.id));
    }
}

fn find<T: 'static>(id: u64) -> Option<Rc<RefCell<T>>> {
    VIEWS.with(|views| views.borrow().get(&id)?.upgrade()?.downcast().ok())
}

#[cfg(test)]
pub(crate) fn playing_in(win: WinId) -> bool {
    AUDIBLE.with(|active| active.borrow().as_ref().is_some_and(|(owner, _, player)| {
        *owner == win && player.upgrade().is_some_and(|player| {
            let state = player.borrow();
            state.opened && state.playing
        })
    }))
}

#[derive(Default)]
pub(super) struct Playing {
    pub player: Option<MediaPlayer>,
    pub playing: bool,
    pub muted: bool,
    pub failed: bool,
    pub position: Duration,
    pub duration: Duration,
    pub natural: Option<(u32, u32)>,
    pub image: Option<Image>,
    opened: bool,
    session: u64,
    seek_at_open: Option<Duration>,
    seek_until: f64,
    pixels: Vec<u8>,
}

impl Playing {
    fn pause(&mut self) {
        if let Some(player) = &self.player {
            player.pause();
            self.position = player.position();
        }
        self.playing = false;
        self.seek_until = 0.0;
    }

    fn stop(&mut self) {
        self.player = None;
        self.image = None;
        self.pixels = Vec::new();
        self.playing = false;
        self.opened = false;
        self.seek_at_open = None;
        self.seek_until = 0.0;
    }

    fn seek(&mut self, to: Duration, video: bool) {
        self.position = to;
        if let Some(player) = &self.player {
            if self.opened {
                player.seek(to);
                if video {
                    self.seek_until = time::now() + 2000.0;
                }
            } else {
                self.seek_at_open = Some(to);
            }
        }
    }

    pub fn frame(&mut self, width: u32, height: u32) {
        if !self.opened || (!self.playing && self.seek_until == 0.0) {
            return;
        }
        let Some(player) = self.player.as_mut() else { return };
        let new = player.has_new_frame();
        self.position = player.position();
        if (new || self.image.as_ref().is_some_and(|p| (p.w, p.h) != (width, height)))
            && player.frame(width, height, &mut self.pixels)
        {
            if new {
                self.seek_until = 0.0;
            }
            let pixels = Pixels { w: width, h: height, data: std::mem::take(&mut self.pixels) };
            if !self.image.as_ref().is_some_and(|p| p.update(&pixels)) {
                self.image = Image::new(&pixels).ok();
            }
            self.pixels = pixels.data;
        }
    }
}

pub(super) struct Playback<A> {
    host: Host<A>,
    video: bool,
    state: Live<Playing>,
}

impl<A: Application> Playback<A> {
    pub fn new(host: Host<A>, video: bool) -> Self {
        Self { host, video, state: Live::new(Playing::default()) }
    }

    pub fn state(&self) -> std::cell::RefMut<'_, Playing> {
        self.state.state.borrow_mut()
    }

    pub fn toggle(&self, file: &Path, speed: f64) {
        let mut state = self.state();
        if state.playing {
            state.pause();
            time::cancel_attachment_frames(self.host.win, self.state.id);
        } else if !state.failed {
            if state.player.is_none() {
                let (host, id, video, session) = (self.host, self.state.id, self.video, next_id());
                let Ok(player) = MediaPlayer::open(file, video, move |event| {
                    post(move |app: &mut A| {
                        let Some(view) = find::<Playing>(id) else { return };
                        let mut s = view.borrow_mut();
                        if s.player.is_none() || s.session != session {
                            return;
                        }
                        let resized = match event {
                            MediaEvent::Opened => {
                                s.opened = true;
                                let player = s.player.as_ref().unwrap();
                                let (natural, duration) = (player.natural_size(), player.duration());
                                let changed = video && natural.is_some() && natural != s.natural;
                                (s.natural, s.duration) = (natural, duration);
                                if let Some(to) = s.seek_at_open.take() {
                                    s.seek(to, video);
                                }
                                changed
                            }
                            MediaEvent::Ended => {
                                s.stop();
                                s.position = Duration::ZERO;
                                false
                            }
                            MediaEvent::Failed => {
                                s.stop();
                                s.failed = true;
                                false
                            }
                        };
                        let seeking_while_paused = s.seek_until != 0.0 && !s.playing;
                        drop(s);
                        if event != MediaEvent::Opened {
                            time::cancel_attachment_frames(host.win, id);
                        } else if seeking_while_paused {
                            Self::tick(host, video, id, Rc::downgrade(&view));
                        }
                        host.changed(app, resized);
                    });
                }) else {
                    state.failed = true;
                    self.host.win.invalidate();
                    return;
                };
                player.set_muted(self.host.muted || state.muted);
                player.set_speed(speed);
                state.seek_at_open = (!state.position.is_zero()).then_some(state.position);
                state.player = Some(player);
                state.session = session;
            }
            AUDIBLE.with(|active| {
                let mut active = active.borrow_mut();
                if let Some((win, id, other)) = active.as_ref() {
                    if let Some(other) = other.upgrade().filter(|p| !Rc::ptr_eq(p, &self.state.state)) {
                        other.borrow_mut().pause();
                        time::cancel_attachment_frames(*win, *id);
                        win.invalidate();
                    }
                }
                *active = Some((self.host.win, self.state.id, Rc::downgrade(&self.state.state)));
            });
            state.playing = true;
            state.player.as_ref().unwrap().play();
            drop(state);
            Self::tick(self.host, self.video, self.state.id, Rc::downgrade(&self.state.state));
        }
        self.host.win.invalidate();
    }

    fn tick(host: Host<A>, video: bool, id: u64, weak: Weak<RefCell<Playing>>) {
        let mut last = time::now();
        time::attachment_frames(host.win, id, move |_: &mut A| {
            let Some(state) = weak.upgrade() else { return false };
            let mut state = state.borrow_mut();
            if !host.win.visible() {
                state.pause();
                return false;
            }
            if state.seek_until != 0.0 && time::now() >= state.seek_until {
                state.seek_until = 0.0;
            }
            if !state.playing && state.seek_until == 0.0 {
                host.win.invalidate();
                return false;
            }
            if video || time::now() - last >= 50.0 {
                last = time::now();
                if !video && state.playing {
                    state.position = state.player.as_ref().map_or(state.position, MediaPlayer::position);
                }
                host.win.invalidate();
            }
            true
        });
    }

    pub fn seek(&self, to: Duration) {
        let mut state = self.state();
        state.seek(to, self.video);
        if self.video && !state.playing && state.seek_until != 0.0 {
            drop(state);
            Self::tick(self.host, self.video, self.state.id, Rc::downgrade(&self.state.state));
        }
        self.host.win.invalidate();
    }

    pub fn mute(&self) {
        let mut state = self.state();
        state.muted = !state.muted;
        if let Some(player) = &state.player {
            player.set_muted(self.host.muted || state.muted);
        }
        self.host.win.invalidate();
    }

    pub fn invalidate(&self) {
        self.host.win.invalidate();
    }

    pub fn scrolled_away(&self) {
        let mut state = self.state();
        if state.playing || state.seek_until != 0.0 {
            state.pause();
            time::cancel_attachment_frames(self.host.win, self.state.id);
        }
    }

    pub fn stop(&self) {
        let mut state = self.state();
        if state.player.is_some() {
            time::cancel_attachment_frames(self.host.win, self.state.id);
            state.stop();
            if self.video {
                state.position = Duration::ZERO;
            }
            self.host.win.invalidate();
        }
    }
}

/// The live microphone meter, with the newest bar at the right.
#[derive(Default)]
pub struct WaveStrip {
    levels: VecDeque<f32>,
    width: Cell<f32>,
}

impl WaveStrip {
    pub fn clear(&mut self) { self.levels.clear(); }

    pub fn add(&mut self, level: f64) {
        let fits = (self.width.get() / BAR_STEP) as usize + 1;
        self.levels.push_back(level.clamp(0.0, 1.0) as f32);
        while self.levels.len() > fits {
            self.levels.pop_front();
        }
    }

    pub fn paint(&self, c: &Canvas, r: Rect, ink: Color) {
        self.width.set(r.w);
        for (i, level) in self.levels.iter().enumerate() {
            let h = 2.5 + level * (r.h - 4.0);
            let x = r.right() - (self.levels.len() - i) as f32 * BAR_STEP;
            c.fill_round(Rect::new(x, r.y + (r.h - h) / 2.0, BAR_WIDTH, h), 1.3, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_keeps_its_attachment_line() {
        let images = ImageStore::new(std::env::temp_dir());
        for path in [
            "images/00000000000000000000000000000000.png",
            "videos/00000000000000000000000000000000.mp4",
            "voice/00000000000000000000000000000000.wav",
        ] {
            let embed = make(&images, path, WinId::NONE).expect("keep the missing attachment");
            assert_eq!(embed.borrow().markup(), image_store::line(path));
        }
        assert!(make(&images, "images/../not-a-note.png", WinId::NONE).is_none());
    }

    #[test]
    fn attachment_preview_workers_bound_concurrent_io() {
        let gate = Arc::new(sync::Barrier::new(3));
        let (send, receive) = mpsc::channel();
        let views: Vec<_> = (0..6).map(|i| {
            let live = Live::new(());
            let (send, gate) = (send.clone(), gate.clone());
            assert!(live.queue_preview(Preview::Video, move |_| {
                send.send(i).unwrap();
                if i < 2 {
                    gate.wait();
                }
            }));
            live
        }).collect();
        let wait = Duration::from_secs(5);
        let mut started = [receive.recv_timeout(wait).unwrap(), receive.recv_timeout(wait).unwrap()];
        started.sort();
        let third = receive.try_recv();
        let (voiced, voice) = mpsc::channel();
        let recording = Live::new(());
        let submitted = recording.queue_preview(Preview::Voice, move |_| { let _ = voiced.send(()); });
        let ready = voice.recv_timeout(wait);
        gate.wait();
        assert!(submitted);
        assert_eq!(ready, Ok(()), "stalled video previews cannot occupy the audio worker");
        assert_eq!(started, [0, 1]);
        assert_eq!(third, Err(mpsc::TryRecvError::Empty));
        for _ in 2..views.len() {
            receive.recv_timeout(wait).unwrap();
        }
    }

    #[test]
    fn clock_uses_the_time_span_components() {
        assert_eq!(clock(Duration::from_millis(59_999)), "0:59");
        assert_eq!(clock(Duration::from_secs(60)), "1:00");
        assert_eq!(clock(Duration::from_secs(3661)), "1:01:01");
    }

    #[test]
    fn muted_players_seek_pause_on_hide_and_release_the_file() {
        use opennote_ui::{run, PixelRect, Place, WindowSpec};
        use std::time::Instant;

        #[link(name = "kernel32")]
        unsafe extern "system" { fn SetErrorMode(mode: u32) -> u32; }
        unsafe { SetErrorMode(0x8003); }

        struct TestWindow(Weak<RefCell<Playing>>);
        impl Application for TestWindow {
            fn event(&mut self, _: WinId, _: &opennote_ui::Event) -> bool { false }
            fn paint(&mut self, _: WinId, _: &Canvas) {
                if let Some(state) = self.0.upgrade() {
                    state.borrow_mut().frame(320, 180);
                }
            }
        }

        fn until(mut ready: impl FnMut() -> bool) {
            let start = Instant::now();
            while !ready() {
                assert!(start.elapsed() < Duration::from_secs(6), "media event timed out");
                run::pump();
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        let win = WindowSpec { place: Place::At(PixelRect::new(-8000, -9000, 320, 180)), no_activate: true, ..Default::default() }.create();
        let host = Host { win, resized: |_: &mut TestWindow, _| {}, muted: true };
        let (video, voice) = (Playback::new(host, true), Playback::new(host, false));
        run::install(TestWindow(Rc::downgrade(&video.state.state)));
        win.show();

        let data = std::env::temp_dir().join(format!("opennote-view-media-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/media");
        let (mp4, wav) = (data.join("tested.mp4"), data.join("tested.wav"));
        std::fs::copy(sample.join("v.mp4"), &mp4).unwrap();
        std::fs::copy(sample.join("a.wav"), &wav).unwrap();

        video.toggle(&mp4, 1.0);
        until(|| video.state().image.is_some());
        assert!(video.state().opened);
        video.toggle(&mp4, 1.0);
        assert!(!video.state().playing);
        let first = video.state().pixels.clone();
        video.seek(Duration::from_secs(4));
        until(|| video.state().seek_until == 0.0);
        assert!(video.state().position.abs_diff(Duration::from_secs(4)) < Duration::from_millis(100));
        assert!(video.state().pixels != first, "a seek while paused presents a different frame");

        video.toggle(&mp4, 1.0);
        video.seek(Duration::from_millis(7700));
        until(|| video.state().player.is_none());
        assert_eq!(video.state().position, Duration::ZERO);
        assert!(video.state().image.is_none(), "the last frame is released on end");

        video.toggle(&mp4, 1.0);
        voice.toggle(&wav, 2.0);
        assert!(!video.state().playing && voice.state().playing);
        until(|| voice.state().position > Duration::from_millis(100));
        win.hide();
        until(|| !voice.state().playing);
        video.stop();
        voice.stop();
        std::fs::remove_file(&mp4).expect("video released at once");
        std::fs::remove_file(&wav).expect("voice released at once");
        let broken = data.join("broken.mp4");
        std::fs::write(&broken, b"not a video").unwrap();
        win.show();
        video.toggle(&broken, 1.0);
        until(|| video.state().failed);
        assert!(!video.state().playing && video.state().player.is_none());
        std::fs::remove_file(broken).expect("a failed video is released at once");
        std::fs::remove_dir(data).unwrap();
        win.destroy();
        run::pump();
    }
}
