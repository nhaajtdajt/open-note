//! Plays a video or a recording inside a note, in place of WPF's MediaPlayer: Media Foundation's
//! media engine without a Direct3D device, whose current frame is copied into a buffer on request.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::{implement, Interface, Result, BSTR, HSTRING};
use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use crate::win32::Com;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaEvent {
    /// The length and the picture's size are known; `seek` works from here on.
    Opened,
    Ended,
    /// Windows can't play this file.
    Failed,
}

/// Belongs to the thread that made it. Dropping it lets go of the file at once, so it can be deleted.
pub struct MediaPlayer {
    engine: IMFMediaEngineEx,
    file: IMFByteStream,
    closed: Arc<AtomicBool>,
    canvas: Option<(u32, u32, IWICBitmap)>,
    _platform: Platform, // last: Media Foundation goes after everything that uses it
}

struct Platform(#[allow(dead_code)] Com);

impl Platform {
    fn start() -> Result<Platform> {
        let com = Com::new();
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)? };
        Ok(Platform(com))
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

impl MediaPlayer {
    /// Opens a file, paused at its start (`play` may follow at once). `video` false is for recordings:
    /// no picture is decoded. `on_event` runs on a thread of Windows: post to the UI thread. It isn't
    /// called any more once the player is dropped.
    pub fn open(file: &Path, video: bool, on_event: impl Fn(MediaEvent) + Send + Sync + 'static) -> Result<MediaPlayer> {
        let platform = Platform::start()?;
        unsafe {
            let path = HSTRING::from(file);
            let file = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, &path)?;
            let closed = Arc::new(AtomicBool::new(false));
            let notify: IMFMediaEngineNotify = Notify { on_event: Box::new(on_event), closed: closed.clone() }.into();
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 2)?;
            let attributes = attributes.ok_or_else(windows::core::Error::empty)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let flags = if video { 0 } else { MF_MEDIA_ENGINE_AUDIOONLY.0 as u32 };
            let engine: IMFMediaEngineEx = factory.CreateInstance(flags, &attributes)?.cast()?;
            let player = MediaPlayer { engine, file, closed, canvas: None, _platform: platform };
            // From an open file rather than an address: any character may be in its name, and it can be closed for sure.
            player.engine.SetSourceFromByteStream(&player.file, &BSTR::from_wide(&path))?;
            Ok(player)
        }
    }

    pub fn play(&self) {
        unsafe {
            let _ = self.engine.Play();
        }
    }

    pub fn pause(&self) {
        unsafe {
            let _ = self.engine.Pause();
        }
    }

    /// Jumps to a moment; playing or paused stays as it is.
    pub fn seek(&self, to: Duration) {
        unsafe {
            let _ = self.engine.SetCurrentTime(to.as_secs_f64());
        }
    }

    pub fn position(&self) -> Duration {
        seconds(unsafe { self.engine.GetCurrentTime() })
    }

    /// Zero until it is open, or when the file doesn't say.
    pub fn duration(&self) -> Duration {
        seconds(unsafe { self.engine.GetDuration() })
    }

    pub fn set_muted(&self, muted: bool) {
        unsafe {
            let _ = self.engine.SetMuted(muted);
        }
    }

    /// 1, 1.5 or 2; voices keep their pitch. May be set before it is open.
    pub fn set_speed(&self, speed: f64) {
        unsafe {
            let _ = self.engine.SetDefaultPlaybackRate(speed); // what opening and playing start from
            let _ = self.engine.SetPlaybackRate(speed);
        }
    }

    /// The picture's size as it should be shown (turned, for a phone's upright video); None for sound or before it is open.
    pub fn natural_size(&self) -> Option<(u32, u32)> {
        let (mut width, mut height) = (0, 0);
        unsafe { self.engine.GetNativeVideoSize(Some(&mut width), Some(&mut height)) }.ok()?;
        (width > 0 && height > 0).then_some((width, height))
    }

    /// Whether there is a picture that hasn't been asked about yet. Ask at every repaint while a video
    /// plays, and after a seek until it says so once: the engine waits for its pictures to be taken,
    /// and a seek nobody asks about never ends.
    pub fn has_new_frame(&self) -> bool {
        let mut time = 0;
        // Called by hand: "no new frame" is a success code (S_FALSE) that the wrapper swallows.
        unsafe { (self.engine.vtable().base__.OnVideoStreamTick)(self.engine.as_raw(), &mut time) == S_OK }
    }

    /// Copies the current picture, filling `width` x `height`, into `bgra` (opaque, top row first, no
    /// gaps; its memory is reused). False when there is none yet.
    pub fn frame(&mut self, width: u32, height: u32, bgra: &mut Vec<u8>) -> bool {
        width > 0 && height > 0 && self.copy_frame(width, height, bgra).is_ok()
    }

    fn copy_frame(&mut self, width: u32, height: u32, bgra: &mut Vec<u8>) -> Result<()> {
        let (canvas_width, canvas_height) = covering(width, height, self.natural_size().unwrap_or((width, height)));
        unsafe {
            if self.canvas.as_ref().is_none_or(|(w, h, _)| (*w, *h) != (canvas_width, canvas_height)) {
                let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let canvas = factory.CreateBitmap(canvas_width, canvas_height, &GUID_WICPixelFormat32bppBGR, WICBitmapCacheOnLoad)?;
                self.canvas = Some((canvas_width, canvas_height, canvas));
            }
            let canvas = &self.canvas.as_ref().unwrap().2;
            let all = RECT { left: 0, top: 0, right: canvas_width as i32, bottom: canvas_height as i32 };
            self.engine.TransferVideoFrame(canvas, None, &all, None)?;
            let middle = WICRect {
                X: ((canvas_width - width) / 2) as i32,
                Y: ((canvas_height - height) / 2) as i32,
                Width: width as i32,
                Height: height as i32,
            };
            bgra.resize(width as usize * height as usize * 4, 0);
            canvas.CopyPixels(&middle, width * 4, bgra)?;
            bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        Ok(())
    }
}

/// The engine keeps the picture's shape and adds black bars, also for a size that is only rounded
/// differently. Then: a slightly bigger canvas, whose middle is all picture.
fn covering(width: u32, height: u32, (natural_width, natural_height): (u32, u32)) -> (u32, u32) {
    let (across, down) = (width as f64 / natural_width as f64, height as f64 / natural_height as f64);
    if (across * natural_height as f64 - height as f64).abs() < 0.5 && (down * natural_width as f64 - width as f64).abs() < 0.5 {
        return (width, height);
    }
    let scale = across.max(down);
    ((natural_width as f64 * scale).ceil() as u32 + 2, (natural_height as f64 * scale).ceil() as u32 + 2)
}

impl Drop for MediaPlayer {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        unsafe {
            let _ = self.engine.Shutdown();
            let _ = self.file.Close();
        }
    }
}

/// The engine answers NaN before the file is open, and infinity for a length it can't know.
fn seconds(s: f64) -> Duration {
    Duration::try_from_secs_f64(s).unwrap_or_default()
}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    on_event: Box<dyn Fn(MediaEvent) + Send + Sync>,
    closed: Arc<AtomicBool>,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        let event = match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => MediaEvent::Opened,
            MF_MEDIA_ENGINE_EVENT_ENDED => MediaEvent::Ended,
            MF_MEDIA_ENGINE_EVENT_ERROR => MediaEvent::Failed,
            _ => return Ok(()),
        };
        if !self.closed.load(Ordering::SeqCst) {
            (self.on_event)(event);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_media::media;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Instant;

    const SOON: Duration = Duration::from_secs(10);

    /// Opened on a copy, muted: nobody hears the tests.
    fn open(name: &str, video: bool) -> (MediaPlayer, Receiver<MediaEvent>, std::path::PathBuf) {
        let dir = crate::win32::temp_dir(&format!("media-{name}-{video}-{:?}", std::thread::current().id()));
        let copy = dir.join(format!("thử #1 % {name}"));
        std::fs::copy(media(name), &copy).unwrap();
        let (tell, events) = channel();
        let player = MediaPlayer::open(&copy, video, move |e| {
            let _ = tell.send(e);
        })
        .unwrap();
        player.set_muted(true);
        (player, events, copy)
    }

    fn close(player: MediaPlayer, file: &Path) {
        drop(player);
        std::fs::remove_file(file).expect("the file is free at once");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    fn wait(mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < SOON, "took too long");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn brightness(bgra: &[u8]) -> f64 {
        bgra.chunks_exact(4).map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0).sum::<f64>() / (bgra.len() / 4) as f64
    }

    #[test]
    fn a_video_plays_seeks_and_ends() {
        let (mut player, events, file) = open("v.mp4", true);
        assert_eq!(events.recv_timeout(SOON), Ok(MediaEvent::Opened));
        assert!((player.duration().as_secs_f64() - 8.0).abs() < 0.2, "{:?}", player.duration());
        let (width, height) = player.natural_size().unwrap();
        assert_eq!((width, height), (640, 360));

        player.play();
        wait(|| player.has_new_frame());
        let mut first = Vec::new();
        assert!(player.frame(320, 180, &mut first));
        assert_eq!(first.len(), 320 * 180 * 4);
        assert!(brightness(&first) > 20.0 && first.chunks_exact(4).all(|p| p[3] == 255));
        let distinct: std::collections::HashSet<&[u8]> = first.chunks_exact(4).collect();
        assert!(distinct.len() > 50, "a picture, not one color");
        wait(|| player.position() > Duration::from_millis(300));

        player.pause();
        std::thread::sleep(Duration::from_millis(300)); // takes effect a moment later
        let paused = player.position();
        std::thread::sleep(Duration::from_millis(300));
        assert!(player.position().abs_diff(paused) < Duration::from_millis(20), "it stays paused");
        while player.has_new_frame() {}
        player.seek(Duration::from_secs(5));
        wait(|| player.has_new_frame()); // a paused video shows where you jumped to
        assert!(player.position().abs_diff(Duration::from_secs(5)) < Duration::from_millis(100), "{:?}", player.position());
        let mut later = Vec::new();
        assert!(player.frame(320, 180, &mut later) && later != first);
        assert!(player.frame(64, 36, &mut later) && later.len() == 64 * 36 * 4);

        // No black bars when the size isn't quite the video's shape.
        for (w, h) in [(321, 180), (323, 181), (299, 168), (200, 200)] {
            assert!(player.frame(w, h, &mut later) && later.len() == (w * h * 4) as usize);
            let column = |x: u32| (0..h).map(|y| brightness(&later[((y * w + x) * 4) as usize..][..4])).sum::<f64>() / h as f64;
            let row = |y: u32| brightness(&later[(y * w * 4) as usize..][..(w * 4) as usize]);
            for (edge, inside) in [(column(0), column(2)), (column(w - 1), column(w - 3)), (row(0), row(2)), (row(h - 1), row(h - 3))] {
                assert!((edge - inside).abs() < 25.0, "{w}x{h}: {edge} next to {inside}");
            }
        }

        player.seek(Duration::from_millis(7600));
        player.play();
        wait(|| {
            player.has_new_frame();
            events.try_recv() == Ok(MediaEvent::Ended)
        });
        close(player, &file);
    }

    #[test]
    fn a_recording_plays_at_double_speed() {
        let (player, events, file) = open("a.wav", false);
        player.set_speed(2.0);
        player.play();
        assert_eq!(events.recv_timeout(SOON), Ok(MediaEvent::Opened));
        assert_eq!(player.natural_size(), None);
        player.seek(Duration::from_secs(1));
        wait(|| player.position() > Duration::from_millis(1300));
        let (at, from) = (Instant::now(), player.position());
        std::thread::sleep(Duration::from_millis(1000));
        let speed = (player.position() - from).as_secs_f64() / at.elapsed().as_secs_f64();
        assert!((speed - 2.0).abs() < 0.3, "{speed}");
        player.set_speed(1.0);
        close(player, &file);
    }

    #[test]
    fn what_cannot_be_played() {
        let dir = crate::win32::temp_dir("media-bad");
        let file = dir.join("bad.mp4");
        std::fs::write(&file, vec![7u8; 5000]).unwrap();
        let (tell, events) = channel();
        let player = MediaPlayer::open(&file, true, move |e| {
            let _ = tell.send(e);
        })
        .unwrap();
        player.play();
        assert_eq!(events.recv_timeout(SOON), Ok(MediaEvent::Failed));
        close(player, &file);
        assert!(MediaPlayer::open(&dir.join("gone.mp4"), true, |_| ()).is_err());
    }

    #[test]
    fn closing_at_any_moment() {
        for i in 0..12 {
            let (mut player, events, file) = open("v.mp4", true);
            player.play();
            match i % 4 {
                0 => {} // right away
                1 => {
                    let _ = events.recv_timeout(SOON);
                }
                2 => {
                    wait(|| player.has_new_frame());
                    assert!(player.frame(160, 90, &mut Vec::new()));
                }
                _ => {
                    let _ = events.recv_timeout(SOON);
                    player.seek(Duration::from_secs(3));
                }
            }
            close(player, &file);
            assert!(events.try_iter().all(|e| e == MediaEvent::Opened));
        }
    }
}
