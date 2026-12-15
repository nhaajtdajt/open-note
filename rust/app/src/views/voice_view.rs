//! Views/VoiceView.cs: waveform, play, seek and speed.

use super::attachment_view::{clock, fraction, icon, label, File, Host, Live, Playback, BAR_STEP, BAR_WIDTH, PAUSE, PLAY, SELECTED};
use opennote_core::{ui::t, wave_file};
use opennote_ui::editor::Attachment;
use opennote_ui::gfx::{Canvas, Color, Point, Rect, Size};
use opennote_ui::Application;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

const HEIGHT: f32 = 48.0;
const BUTTON: f32 = 17.0;
const WAVE_LEFT: f32 = BUTTON * 2.0 + 18.0;
const SPEEDS: [f64; 3] = [1.0, 1.5, 2.0];
const SPEED_TEXT: [&str; 3] = ["1×", "1.5×", "2×"];
const MISSING: &str = "[recording not found]";
const BAD: &str = "[recording can't be played]";

#[derive(Default)]
struct Wave {
    length: Duration,
    bars: Vec<f64>,
    problem: Option<&'static str>,
}

pub(super) struct VoiceView<A> {
    file: File,
    wave: Live<Wave>,
    speed: usize,
    seeking: bool,
    playback: Playback<A>,
}

fn problem(e: &io::Error) -> &'static str {
    if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidInput) { MISSING } else { BAD }
}

impl<A: Application> VoiceView<A> {
    pub fn new(file: File, host: Host<A>) -> Self {
        let wave = Live::new(Wave::default());
        match std::fs::File::open(&file.full) {
            Ok(mut reader) => {
                let id = wave.id;
                std::thread::spawn(move || {
                    let result = wave_file::read_waveform(&mut reader, 96);
                    host.deliver(id, result, |wave: &mut Wave, result| {
                        match result {
                            Ok((length, bars)) => (wave.length, wave.bars) = (length, bars),
                            Err(e) => wave.problem = Some(problem(&e)),
                        }
                        false
                    });
                });
            }
            Err(e) => wave.state.borrow_mut().problem = Some(problem(&e)),
        }
        Self { file, wave, speed: 0, seeking: false, playback: Playback::new(host, false) }
    }
}

fn wave_right(width: f32) -> f32 {
    (WAVE_LEFT + 10.0).max(width - 74.0)
}

fn bar_height(bars: &[f64], i: usize, count: usize) -> f32 {
    let a = i * bars.len() / count;
    let b = ((i + 1) * bars.len() / count).max(a + 1).min(bars.len());
    bars[a..b].iter().fold(3.0f64, |h, &v| h.max(v * 25.0)) as f32
}

impl<A: Application> Attachment for VoiceView<A> {
    fn markup(&self) -> String { self.file.markup() }
    fn file(&self) -> Option<PathBuf> { Some(self.file.full.clone()) }
    fn opens(&self) -> bool { false }

    fn size(&self, width: f32, _: f32) -> Size {
        Size::new(width.clamp(130.0, 360.0), HEIGHT)
    }

    fn paint(&self, c: &Canvas, r: Rect, selected: bool, ink: Color) {
        let state = self.playback.state();
        let wave = self.wave.state.borrow();
        let ink_alpha = |a| ink.with_alpha(a);
        let area = r.inset(0.5);
        c.fill_round(area, HEIGHT / 2.0, ink_alpha(0x12));
        c.stroke_round(area, HEIGHT / 2.0, if selected { SELECTED } else { ink_alpha(0x22) }, if selected { 2.0 } else { 1.0 });
        let y = r.center().y;
        if let Some(problem) = wave.problem.or(state.failed.then_some(BAD)) {
            c.centered(t(problem), &label(12.0), r.center(), ink_alpha(0xAA));
            return;
        }

        let button = Point::new(r.x + 7.0 + BUTTON, y);
        c.fill_ellipse(button, BUTTON, BUTTON, ink_alpha(0xE0));
        let light = u16::from(ink.r()) + u16::from(ink.g()) + u16::from(ink.b()) > 382;
        let (glyph, dx) = if state.playing { (PAUSE, 0.0) } else { (PLAY, 1.0) };
        c.centered(glyph, &icon(13.0), button.offset(dx, 0.0), if light { Color::BLACK } else { Color::WHITE });

        let count = (((wave_right(r.w) - WAVE_LEFT) / BAR_STEP) as usize).max(1);
        let played = fraction(state.position, wave.length);
        for i in 0..count {
            let h = bar_height(&wave.bars, i, count);
            let alpha = if (i as f32 + 0.5) / count as f32 <= played { 0xE0 } else { 0x48 };
            c.fill_round(Rect::new(r.x + WAVE_LEFT + i as f32 * BAR_STEP, y - h / 2.0, BAR_WIDTH, h), 1.3, ink_alpha(alpha));
        }

        let position = if state.playing || !state.position.is_zero() { state.position } else { wave.length };
        c.centered(&clock(position), &label(11.5), Point::new(r.right() - 54.0, y), ink_alpha(0xC8));
        let chip = Rect::new(r.right() - 36.0, y - 10.0, 28.0, 20.0);
        c.fill_round(chip, 10.0, ink_alpha(if self.speed > 0 { 0x30 } else { 0x16 }));
        c.centered(SPEED_TEXT[self.speed], &label(10.5), chip.center(), ink_alpha(0xC8));
    }

    fn press(&mut self, at: Point, size: Size) -> bool {
        self.seeking = false;
        if self.wave.state.borrow().problem.is_some() || self.playback.state().failed {
            return false;
        }
        if at.x < WAVE_LEFT - 4.0 {
            self.playback.toggle(&self.file.full, SPEEDS[self.speed]);
        } else if at.x > size.w - 34.0 {
            self.speed = (self.speed + 1) % SPEEDS.len();
            if let Some(player) = &self.playback.state().player {
                player.set_speed(SPEEDS[self.speed]);
            }
            self.playback.invalidate();
        } else {
            self.seeking = true;
            self.drag(at, size);
        }
        true
    }

    fn drag(&mut self, at: Point, size: Size) {
        if self.seeking {
            let part = ((at.x - WAVE_LEFT) / (wave_right(size.w) - WAVE_LEFT)).clamp(0.0, 1.0);
            self.playback.seek(self.wave.state.borrow().length.mul_f64(part as f64));
        }
    }

    fn scrolled_away(&self) { self.playback.scrolled_away(); }
    fn stop(&mut self) { self.playback.stop(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_wave_keeps_the_loudest_sample_per_bar() {
        assert_eq!(bar_height(&[0.0, 1.0, 0.3, 0.0], 0, 2), 25.0);
        assert_eq!(bar_height(&[0.0, 1.0, 0.3, 0.0], 1, 2), 7.5);
        assert_eq!(bar_height(&[], 2, 4), 3.0);
    }
}
