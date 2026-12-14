//! Geometry from WPF's path language ("M 10,1.7 L 12.65,7.26 … Z").

use super::{factories, Point, Rect, Size};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_core::Interface;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone)]
pub struct Path(pub(super) ID2D1Geometry);

pub(super) fn v(p: Point) -> Vector2 {
    Vector2::new(p.x, p.y)
}

impl Path {
    /// Reads XAML path data. Unknown text ends the path there (the data is ours, not a user's).
    pub fn parse(data: &str) -> Path {
        build(|sink| read(data, sink))
    }

    pub fn polygon(points: &[Point]) -> Path {
        build(|sink| unsafe {
            if let Some((first, rest)) = points.split_first() {
                sink.BeginFigure(v(*first), D2D1_FIGURE_BEGIN_FILLED);
                for p in rest {
                    sink.AddLine(v(*p));
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
        })
    }

    pub(super) fn rounded(r: Rect, c: super::Corners) -> Path {
        let max = (r.w.min(r.h) / 2.0).max(0.0);
        let c = c.map(|x| x.clamp(0.0, max));
        build(|sink| unsafe {
            let arc = |to: Point, radius: f32| {
                if radius > 0.0 {
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(to),
                        size: D2D_SIZE_F { width: radius, height: radius },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                }
            };
            let (x, y, right, bottom) = (r.x, r.y, r.right(), r.bottom());
            sink.BeginFigure(Vector2::new(x + c.tl, y), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2::new(right - c.tr, y));
            arc(Point::new(right, y + c.tr), c.tr);
            sink.AddLine(Vector2::new(right, bottom - c.br));
            arc(Point::new(right - c.br, bottom), c.br);
            sink.AddLine(Vector2::new(x + c.bl, bottom));
            arc(Point::new(x, bottom - c.bl), c.bl);
            sink.AddLine(Vector2::new(x, y + c.tl));
            arc(Point::new(x + c.tl, y), c.tl);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        })
    }

    /// The outline without any pen.
    pub fn bounds(&self) -> Rect {
        let r = unsafe { self.0.GetBounds(None) }.unwrap_or_default();
        Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
    }

    pub fn transformed(&self, m: &Matrix3x2) -> Path {
        match unsafe { factories().d2d.CreateTransformedGeometry(&self.0, m) } {
            Ok(g) => Path(g.into()),
            Err(_) => self.clone(),
        }
    }

    /// WPF's `Stretch="Uniform"`: scaled to fill `size` with room for a pen of this width, from (0,0).
    pub fn uniform(&self, size: Size, pen: f32) -> Path {
        let b = self.bounds();
        let k = ((size.w - pen).max(0.0) / b.w.max(1e-6)).min((size.h - pen).max(0.0) / b.h.max(1e-6));
        self.transformed(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: pen / 2.0 - b.x * k, M32: pen / 2.0 - b.y * k })
    }
}

fn build(draw: impl FnOnce(&ID2D1GeometrySink)) -> Path {
    unsafe {
        let g = factories().d2d.CreatePathGeometry().expect("a geometry");
        let sink = g.Open().expect("a new geometry opens");
        draw(&sink);
        let _ = sink.Close();
        Path(g.cast().expect("a path geometry is a geometry"))
    }
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.i += 1;
        }
    }

    fn more(&mut self) -> bool {
        self.skip();
        self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || b"+-.".contains(c))
    }

    fn num(&mut self) -> f32 {
        self.skip();
        let start = self.i;
        let mut dot = false;
        while let Some(&c) = self.s.get(self.i) {
            let ok = match c {
                b'0'..=b'9' => true,
                b'+' | b'-' => self.i == start || self.s[self.i - 1] | 32 == b'e',
                b'.' => !std::mem::replace(&mut dot, true),
                b'e' | b'E' => self.i > start,
                _ => false,
            };
            if !ok {
                break;
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok().and_then(|t| t.parse().ok()).unwrap_or(0.0)
    }
}

fn read(data: &str, sink: &ID2D1GeometrySink) {
    let mut r = Reader { s: data.as_bytes(), i: 0 };
    let (mut at, mut start, mut control) = (Point::default(), Point::default(), Point::default());
    let (mut open, mut command, mut last) = (false, b' ', b' ');
    unsafe {
        sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
        loop {
            r.skip();
            let Some(&c) = r.s.get(r.i) else { break };
            if c.is_ascii_alphabetic() {
                command = c;
                r.i += 1;
            } else if !r.more() || matches!(command, b'Z' | b'z') {
                break;
            }
            let relative = command.is_ascii_lowercase();
            let base = if relative { at } else { Point::default() };
            let point = |r: &mut Reader| {
                let x = r.num();
                Point::new(base.x + x, base.y + r.num())
            };
            let upper = command.to_ascii_uppercase();
            if !matches!(upper, b'F' | b'M' | b'Z') && !open {
                sink.BeginFigure(v(at), D2D1_FIGURE_BEGIN_FILLED);
                open = true;
            }
            match upper {
                b'F' => sink.SetFillMode(if r.num() == 0.0 { D2D1_FILL_MODE_ALTERNATE } else { D2D1_FILL_MODE_WINDING }),
                b'M' => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    at = point(&mut r);
                    start = at;
                    sink.BeginFigure(v(at), D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                    command = if relative { b'l' } else { b'L' }; // more points after a move are lines
                }
                b'L' => {
                    at = point(&mut r);
                    sink.AddLine(v(at));
                }
                b'H' => {
                    at.x = base.x + r.num();
                    sink.AddLine(v(at));
                }
                b'V' => {
                    at.y = base.y + r.num();
                    sink.AddLine(v(at));
                }
                b'C' | b'S' => {
                    let mirrored = if matches!(last, b'C' | b'S') { Point::new(2.0 * at.x - control.x, 2.0 * at.y - control.y) } else { at };
                    let first = if upper == b'C' { point(&mut r) } else { mirrored };
                    control = point(&mut r);
                    at = point(&mut r);
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(first), point2: v(control), point3: v(at) });
                }
                b'Q' | b'T' => {
                    control = match (upper, last) {
                        (b'Q', _) => point(&mut r),
                        (_, b'Q' | b'T') => Point::new(2.0 * at.x - control.x, 2.0 * at.y - control.y),
                        _ => at,
                    };
                    at = point(&mut r);
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: v(control), point2: v(at) });
                }
                b'A' => {
                    let (rx, ry, angle, large, sweep) = (r.num(), r.num(), r.num(), r.num(), r.num());
                    at = point(&mut r);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(at),
                        size: D2D_SIZE_F { width: rx, height: ry },
                        rotationAngle: angle,
                        sweepDirection: if sweep == 0.0 { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_CLOCKWISE },
                        arcSize: if large == 0.0 { D2D1_ARC_SIZE_SMALL } else { D2D1_ARC_SIZE_LARGE },
                    });
                }
                b'Z' => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    }
                    (open, at) = (false, start);
                }
                _ => break,
            }
            last = upper;
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn near(a: Rect, b: Rect) {
        for (x, y) in [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)] {
            assert!((x - y).abs() < 0.02, "{a:?} {b:?}");
        }
    }

    #[test]
    fn reads_the_paths_the_app_uses() {
        let star = Path::parse("M 10,1.7 L 12.65,7.26 L 18.75,8.06 L 14.28,12.29 L 15.41,18.34 L 10,15.4 L 4.59,18.34 L 5.72,12.29 L 1.25,8.06 L 7.35,7.26 Z");
        near(star.bounds(), Rect::new(1.25, 1.7, 17.5, 16.64));
        near(star.uniform(Size::new(31.0, 31.0), 1.0).bounds(), Rect::new(0.5, 0.5, 30.0, 28.526));
        near(Path::parse("M 8,34 A 48,17 0 1 1 104,34 A 48,17 0 1 1 8,34 Z").bounds(), Rect::new(8.0, 17.0, 96.0, 34.0));
        near(Path::parse("M 30,50 h 1.6 v 1.6 h -1.6 Z M 44,53 h 1.6 v 1.6 h -1.6 Z").bounds(), Rect::new(30.0, 50.0, 15.6, 4.6));
        near(Path::parse("F1M10,1.2L4.7,9.1 4.5,9.1 0,5.2 1.3,3.5 4.3,6.1 8.3,0 10,1.2z").bounds(), Rect::new(0.0, 0.0, 10.0, 9.1));
        near(Path::parse("F1M9.97,1.22L8.33331,1.52588E-05 0-4z").bounds(), Rect::new(0.0, -4.0, 9.97, 5.22));
    }
}
