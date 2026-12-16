//! Views/VideoView.cs: still picture, in-place video, and its controls.

use super::attachment_view::{clock, fraction, icon, label, File, Host, Live, Playback, Preview, BORDER, MUTED, PAUSE, PLAY, SELECTED, SOUND};
use opennote_core::ui::t;
use opennote_platform::shell_media;
use opennote_ui::editor::Attachment;
use opennote_ui::gfx::{Align, Brush, Canvas, Color, Fit, Image, Pixels, Point, Rect, Size, Text};
use opennote_ui::Application;
use std::path::PathBuf;
use std::time::Duration;

const RADIUS: f32 = 8.0;
const BAR: f32 = 34.0;
const TRACK_LEFT: f32 = 34.0;
const BACK: Color = Color::hex(0x18181A);
const DISC: Color = Color(0xC8141416);
const TRACK: Color = Color(0x66FFFFFF);
const SHADE: &[(f32, Color)] = &[(0.0, Color::CLEAR), (1.0, Color(0xB0000000))];

#[derive(Default)]
struct Still {
    image: Option<Image>,
    length: Duration,
}

pub(super) struct VideoView<A> {
    file: File,
    missing: bool,
    preview_unavailable: bool,
    hover: bool,
    seeking: bool,
    still: Live<Still>,
    playback: Playback<A>,
}

impl<A: Application> VideoView<A> {
    pub fn new(file: File, host: Host<A>) -> Self {
        let missing = !file.full.is_file();
        let still = Live::new(Still::default());
        let preview_unavailable = if !missing {
            let path = file.full.clone();
            !still.queue_preview(Preview::Video, move |id| {
                let image = shell_media::thumbnail(&path, 640);
                let length = shell_media::length(&path);
                host.deliver(id, (image, length), |still: &mut Still, (image, length)| {
                    still.image = image.and_then(|p| Image::new(&Pixels { w: p.width, h: p.height, data: p.bgra }).ok());
                    still.length = length;
                    still.image.is_some()
                });
            })
        } else { false };
        Self { file, missing, preview_unavailable, hover: false, seeking: false, still, playback: Playback::new(host, true) }
    }

    fn length(&self) -> Duration {
        let duration = self.playback.state().duration;
        if duration.is_zero() { self.still.state.borrow().length } else { duration }
    }
}

fn video_size(width: f32, natural: Option<(u32, u32)>) -> Size {
    let aspect = natural.map_or(16.0 / 9.0, |(w, h)| w as f32 / h as f32);
    let width = width.min(960.0).min(420.0 * aspect);
    Size::new(width, width / aspect)
}

fn time_width(width: f32) -> f32 {
    if width < 190.0 { 0.0 } else { 84.0 }
}

fn track_right(width: f32) -> f32 {
    width - BAR - time_width(width)
}

impl<A: Application> Attachment for VideoView<A> {
    fn markup(&self) -> String { self.file.markup() }
    fn file(&self) -> Option<PathBuf> { Some(self.file.full.clone()) }

    fn size(&self, width: f32, _: f32) -> Size {
        let natural = self.playback.state().natural.or_else(|| self.still.state.borrow().image.as_ref().map(|p| (p.w, p.h)));
        video_size(width, natural)
    }

    fn paint(&self, c: &Canvas, r: Rect, selected: bool, _: Color) {
        let length = self.length();
        let mut state = self.playback.state();
        state.frame((r.w * c.scale()).round() as u32, (r.h * c.scale()).round() as u32);
        let problem = if self.missing { Some(t("[video not found]")) }
            else if state.failed || (self.preview_unavailable && !state.playing && state.image.is_none()) {
                Some(t("Windows can't play this video here. Double-click to open it."))
            }
            else { None };

        c.clip_round(r, RADIUS, |c| {
            c.fill_rect(r, BACK);
            let still = self.still.state.borrow();
            if let Some(p) = state.image.as_ref().or(still.image.as_ref()) {
                c.image(p, r);
            }
            let middle = r.center();
            if let Some(problem) = problem {
                let width = (r.w - 24.0).max(40.0);
                let text = Text::new(problem, &label(12.0), Fit::Wrap(width)).align(width, Align::Center);
                c.text(&text, Point::new(r.x + 12.0, middle.y - text.size.h / 2.0), Color::WHITE);
            } else if !state.playing {
                c.fill_ellipse(middle, 24.0, 24.0, DISC);
                c.centered(PLAY, &icon(18.0), middle.offset(1.0, 0.0), Color::WHITE);
            }

            if state.player.is_some() && (self.hover || !state.playing) {
                let shade = Rect::new(r.x, r.bottom() - BAR * 1.6, r.w, BAR * 1.6);
                c.fill_rect(shade, Brush::Linear(Point::new(0.5, 0.0), Point::new(0.5, 1.0), SHADE));
                let y = r.bottom() - BAR / 2.0;
                c.centered(if state.playing { PAUSE } else { PLAY }, &icon(13.0), Point::new(r.x + 18.0, y), Color::WHITE);
                c.centered(if state.muted { MUTED } else { SOUND }, &icon(13.0), Point::new(r.right() - 18.0, y), Color::WHITE);
                let left = r.x + TRACK_LEFT;
                let right = r.x + (track_right(r.w) - 8.0).max(TRACK_LEFT);
                let at = left + (right - left) * fraction(state.position, length);
                c.fill_round(Rect::new(left, y - 2.0, right - left, 4.0), 2.0, TRACK);
                c.fill_round(Rect::new(left, y - 2.0, at - left, 4.0), 2.0, Color::WHITE);
                c.fill_ellipse(Point::new(at, y), 5.5, 5.5, Color::WHITE);
                if time_width(r.w) > 0.0 {
                    let text = format!("{} / {}", clock(state.position), clock(length));
                    c.centered(&text, &label(11.0), Point::new(right + 8.0 + time_width(r.w) / 2.0, y), Color::WHITE);
                }
            } else if state.player.is_none() && !length.is_zero() && problem.is_none() {
                let text = Text::single(&clock(length), &label(11.0));
                let chip = Rect::new(r.right() - text.size.w - 18.0, r.bottom() - 26.0, text.size.w + 12.0, 19.0);
                c.fill_round(chip, 5.0, DISC);
                c.text(&text, Point::new(chip.x + 6.0, chip.y + (chip.h - text.size.h) / 2.0), Color::WHITE);
            }
        });
        c.stroke_round(r.inset(0.5), RADIUS, if selected { SELECTED } else { BORDER }, if selected { 2.0 } else { 1.0 });
    }

    fn press(&mut self, at: Point, size: Size) -> bool {
        self.seeking = false;
        let state = self.playback.state();
        if self.missing || state.failed {
            return false;
        }
        let in_bar = at.y >= size.h - BAR;
        if state.player.is_some() && in_bar {
            if at.x >= size.w - BAR {
                drop(state);
                self.playback.mute();
                return true;
            }
            if at.x >= TRACK_LEFT - 4.0 {
                drop(state);
                self.seeking = true;
                self.drag(at, size);
                return true;
            }
        }
        if !state.playing && !in_bar && at.distance(Point::new(size.w / 2.0, size.h / 2.0)) > 34.0 {
            return false;
        }
        drop(state);
        self.playback.toggle(&self.file.full, 1.0);
        true
    }

    fn drag(&mut self, at: Point, size: Size) {
        let length = self.length();
        if self.seeking && !length.is_zero() && self.playback.state().player.is_some() {
            let part = ((at.x - TRACK_LEFT) / (track_right(size.w) - TRACK_LEFT).max(1.0)).clamp(0.0, 1.0);
            self.playback.seek(length.mul_f64(part as f64));
        }
    }

    fn hover(&mut self, at: Option<Point>, _: Size) -> bool {
        std::mem::replace(&mut self.hover, at.is_some()) != self.hover
    }

    fn scrolled_away(&self) { self.playback.scrolled_away(); }

    fn stop(&mut self) {
        self.seeking = false;
        self.playback.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_and_wide_video_keep_their_shape() {
        assert_eq!(video_size(460.0, Some((360, 640))), Size::new(236.25, 420.0));
        assert_eq!(video_size(1200.0, Some((1920, 240))), Size::new(960.0, 120.0));
        assert_eq!(track_right(189.0), 155.0);
        assert_eq!(track_right(190.0), 72.0);
    }
}
