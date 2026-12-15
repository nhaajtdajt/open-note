//! cargo run --offline -p opennote-app --example media -- --data D:\\onl-test\\media\\example
//! The three files can be replaced in that folder. Playback in this example is always muted.

use opennote_app::views::attachment_view::make_for;
use opennote_core::{image_store, palette, screen_math::PixelRect, ImageStore};
use opennote_ui::editor::{Editor, Kind, Look, Reply};
use opennote_ui::gfx::{Canvas, Color, Pixels, Rect, Size};
use opennote_ui::{outside, quit, run, Application, Event, Place, WinId, WindowSpec};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PICTURE: &str = "images/11111111111111111111111111111111.png";
const VIDEO: &str = "videos/22222222222222222222222222222222.mp4";
const VOICE: &str = "voice/33333333333333333333333333333333.wav";
const PAPER: Color = Color::hex(0xD4F2DA);

struct Demo {
    win: WinId,
    editor: Editor,
}

impl Demo {
    fn new(images: ImageStore, capture: bool) -> Self {
        let place = if capture { Place::At(PixelRect::new(-8000, -9000, 430, 535)) } else { Place::CenterInside(Size::new(344.0, 428.0)) };
        let win = WindowSpec { title: "Open Note media", place, framed: !capture, resizable: true, no_activate: capture, back: PAPER, ..Default::default() }.create();
        let (r, g, b) = palette::ink("#D4F2DA");
        let look = Look { ink: Color::rgb(r, g, b), ..Look::note("Consolas, Cascadia Mono, Segoe UI Symbol", 14.0 * 0.98) };
        let mut editor = Editor::new(win, Kind::Rich, look);
        let lines = [PICTURE, VIDEO, VOICE].map(image_store::line);
        editor.load(&lines.join("\r\n"), |path| make_for(&images, path, win, Self::resized, true));
        win.show();
        Self { win, editor }
    }

    fn resized(&mut self, _: WinId) {
        self.editor.attachment_resized();
    }
}

impl Application for Demo {
    fn event(&mut self, _: WinId, e: &Event) -> bool {
        if matches!(e, Event::Destroyed) {
            for embed in self.editor.attachments() {
                embed.borrow_mut().stop();
            }
            quit();
            return true;
        }
        let answer = self.editor.event(e);
        if let Reply::Open(embed) = &answer {
            if let Some(path) = embed.borrow().file() {
                outside(move || opennote_platform::system::open(path), |_: &mut Demo, _| {});
            }
        }
        answer.handled()
    }

    fn paint(&mut self, _: WinId, c: &Canvas) {
        let r = Rect::at(Default::default(), c.size());
        c.fill_rect(r, PAPER);
        self.editor.set_rect(r);
        self.editor.paint(c);
    }
}

fn populate(images: &ImageStore) -> io::Result<()> {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/media");
    for (relative, source) in [(PICTURE, None), (VIDEO, Some("v.mp4")), (VOICE, Some("a.wav"))] {
        let file = images.full_path(relative).unwrap();
        if file.exists() {
            continue;
        }
        std::fs::create_dir_all(file.parent().unwrap())?;
        if let Some(source) = source {
            std::fs::copy(sample.join(source), file)?;
        } else {
            let (w, h) = (1220, 280);
            let data = (0..w * h).flat_map(|i| {
                let (x, y) = (i % w, i / w);
                if x / 60 % 2 == y / 60 % 2 { [121, 101, 75, 255] } else { [165, 187, 239, 255] }
            }).collect();
            let png = Pixels { w, h, data }.to_png().map_err(io::Error::other)?;
            std::fs::write(file, png)?;
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn SetErrorMode(mode: u32) -> u32; }
    unsafe { SetErrorMode(0x8003); }
    let mut args = std::env::args_os().skip(1);
    let (mut data, mut shot) = (None, None);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data") => data = args.next().map(PathBuf::from),
            Some("--shot") => shot = args.next().map(PathBuf::from),
            _ => return Err(io::Error::other("Use --data <demo folder> [--shot <PNG>]")),
        }
    }
    let data = data.ok_or_else(|| io::Error::other("Use --data <demo folder>"))?;
    std::fs::create_dir_all(&data)?;
    let images = ImageStore::new(std::path::absolute(data)?);
    populate(&images)?;
    if let Some(shot) = shot {
        std::env::set_var("OPENNOTE_TEST_INPUT", "1");
        let demo = Demo::new(images, true);
        let win = demo.win;
        run::install(demo);
        let until = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < until {
            run::pump();
            std::thread::sleep(Duration::from_millis(10));
        }
        let png = run::picture(win).to_png().map_err(io::Error::other)?;
        std::fs::write(shot, png)?;
        win.destroy();
    } else {
        run(move || Demo::new(images, false));
    }
    Ok(())
}
