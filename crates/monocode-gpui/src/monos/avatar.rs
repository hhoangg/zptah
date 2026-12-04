//! PixelMascot.tsx / pixelMascots.ts rendered as native quads.
use gpui::{AnyElement, Hsla, canvas, div, prelude::*, px, rgb, rgba};
use serde::Deserialize;
use std::sync::LazyLock;
#[derive(Deserialize)]
struct Sprite {
    name: String,
    rest: Vec<String>,
    talk: Vec<String>,
    eyes: [Vec<[u32; 2]>; 2],
}
static SPRITES: LazyLock<Vec<Sprite>> =
    LazyLock::new(|| serde_json::from_str(include_str!("sprites.json")).unwrap());
fn tone(mut c: Hsla, t: f32) -> Hsla {
    c.l = if t >= 0. {
        c.l + (1. - c.l) * t
    } else {
        c.l * (1. + t)
    };
    c
}
fn material(name: &str, x: usize, y: usize, base: Hsla) -> Hsla {
    match name {
        "ghost" if y >= 6 => tone(base, -0.08),
        "robot" => match y {
            0 => rgb(0xf0d9b1).into(),
            2 | 3 => tone(base, 0.26),
            4 => tone(base, -0.24),
            _ => base,
        },
        "cat" if (x == 2 || x == 5) && y == 1 => rgb(0xd78f8b).into(),
        "cat" if y <= 1 => tone(base, -0.03),
        "cat" if y == 5 || y == 6 => tone(base, 0.07),
        "crab" if y <= 1 => tone(base, 0.05),
        "mushroom" if y >= 5 => rgb(0xf1e3be).into(),
        "rocket" if y >= 6 => rgb(0xf9c081).into(),
        "rocket" if y == 5 => tone(base, -0.25),
        "dino" if y == 2 && x >= 5 => rgb(0xece0ae).into(),
        "frog" if y == 4 => tone(rgb(0xf5e7ad).into(), -0.03),
        _ => base,
    }
}
/// Only a working Mono moves. An idle one rests: it holds no lease on the
/// shared clock, so a roster of idle avatars costs no frames. `_still` is kept
/// for callers that already say so.
pub(crate) fn avatar(name: &str, color: u32, status: &str, side: f32, _still: bool) -> AnyElement {
    let index = SPRITES.iter().position(|m| m.name == name).unwrap_or(1);
    let status = status.to_string();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            // Only "working" animates; idle and "needs-you" hold still, so they
            // must not keep the clock running.
            let working = status == "working";
            // Pixel art reads fine at a low frame rate.
            let animate = working && crate::pulse::request(crate::pulse::Rate::Half, window, cx);
            let t = crate::pulse::elapsed(cx).as_secs_f32();
            let talk = animate && status == "working" && (t * 3.).floor() as u64 % 2 == 1;
            let sprite = &SPRITES[index];
            let rows = if talk { &sprite.talk } else { &sprite.rest };
            let unit = bounds.size.width / 16.;
            let hop = if animate {
                -(t * 9.).sin().abs() * 0.9
            } else {
                0.
            };
            let draw = |x: f32, y: f32, w: f32, h: f32, color: Hsla, window: &mut gpui::Window| {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        bounds.origin + gpui::point(unit * x, unit * (y + hop)),
                        gpui::size(unit * w, unit * h),
                    ),
                    color,
                ));
            };
            let mut base: Hsla = rgb(color).into();
            base.s *= 0.55;
            base.l += (0.82 - base.l) * 0.55;
            let filled = |x: isize, y: isize| {
                x >= 0
                    && y >= 0
                    && rows
                        .get(y as usize)
                        .and_then(|s| s.as_bytes().get(x as usize))
                        == Some(&b'#')
            };
            for depth in [true, false] {
                for (y, row) in rows.iter().enumerate() {
                    for (x, pixel) in row.bytes().enumerate() {
                        if pixel != b'#' {
                            continue;
                        }
                        let face = tone(
                            material(&sprite.name, x, y, base),
                            0.04 + (7. - y as f32) * 0.009 + (3. - x as f32) * 0.006,
                        );
                        let offset = if depth { 0.14 } else { 0. };
                        draw(
                            2. + (x as f32 + offset) * 1.5,
                            2. + (y as f32 + offset * 0.66) * 1.5,
                            1.5,
                            1.5,
                            if depth { tone(face, -0.32) } else { face },
                            window,
                        );
                        if !depth {
                            if !filled(x as isize, y as isize - 1) {
                                draw(
                                    2. + x as f32 * 1.5,
                                    2. + y as f32 * 1.5,
                                    1.5,
                                    0.12,
                                    rgba(0xffffed3d).into(),
                                    window,
                                );
                            }
                            if !filled(x as isize - 1, y as isize) {
                                draw(
                                    2. + x as f32 * 1.5,
                                    2. + y as f32 * 1.5,
                                    0.09,
                                    1.5,
                                    rgba(0xffffed21).into(),
                                    window,
                                );
                            }
                        }
                    }
                }
            }
            for &[x, y] in &sprite.eyes[usize::from(talk)] {
                let x = 2. + x as f32 * 1.5;
                let y = 2. + y as f32 * 1.5;
                let blink =
                    animate && status != "needs-you" && (t + index as f32 * 0.37) % 5.2 > 5.05;
                if blink {
                    draw(x, y + 0.825, 1.5, 0.375, rgb(0x263331).into(), window);
                } else {
                    draw(
                        x,
                        y,
                        1.5,
                        1.5,
                        rgb(if sprite.name == "rocket" {
                            0x243e51
                        } else {
                            0x263331
                        })
                        .into(),
                        window,
                    );
                    draw(
                        x + 0.225,
                        y + 0.225,
                        0.375,
                        0.375,
                        rgba(0xfffff4bf).into(),
                        window,
                    );
                }
            }
            if sprite.name == "mushroom" {
                for (x, y, w, h) in [
                    (3., 0.42, 0.6, 0.35),
                    (1.65, 1.4, 0.5, 0.38),
                    (5.5, 1.7, 0.35, 0.4),
                ] {
                    draw(
                        2. + x * 1.5,
                        2. + (y + if talk { 1. } else { 0. }) * 1.5,
                        w * 1.5,
                        h * 1.5,
                        rgba(0xfff8e2a8).into(),
                        window,
                    );
                }
            }
            if status == "needs-you" {
                draw(12.5, -2.5, 3., 3., rgb(0xffd24a).into(), window);
                draw(13.25, 0.5, 1.5, 1., rgb(0x8c8680).into(), window);
            }
        },
    )
    .size(px(side))
    .flex_shrink_0()
    .into_any_element()
}

/// The pixel art spans 12 of the 16 grid units of an avatar's box and starts at
/// unit 2, so a plain `avatar` leaves a quarter of its box empty.
const GRID_UNITS: f32 = 16.;
const ART_UNITS: f32 = 12.;
const ART_ORIGIN: f32 = 2.;

/// The size of the avatar box whose art is `side` wide, and how far that box
/// is shifted up and left so the art's top-left lands on the origin.
pub(crate) fn fill_geometry(side: f32) -> (f32, f32) {
    (side * GRID_UNITS / ART_UNITS, side * ART_ORIGIN / ART_UNITS)
}

/// The avatar scaled so that its art (not its box) fills a `side` square, for
/// surfaces like the dock where the picture should fill the seat. The hop of a
/// working avatar rises into the empty margin above. At 40 px each sprite
/// pixel is exactly 5 px.
pub(crate) fn avatar_fill(
    name: &str,
    color: u32,
    status: &str,
    side: f32,
    still: bool,
) -> AnyElement {
    let (full, inset) = fill_geometry(side);
    div()
        .relative()
        .size(px(side))
        .flex_shrink_0()
        .child(
            div()
                .absolute()
                .left(px(-inset))
                .top(px(-inset))
                .child(avatar(name, color, status, full, still)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fill_variant_makes_the_art_cover_the_requested_side() {
        for side in [28., 40., 44.8, 56.] {
            let (full, inset) = fill_geometry(side);
            // The art spans 12 of 16 units of the scaled box, from unit 2.
            let unit = full / 16.;
            assert!((unit * 12. - side).abs() < 1e-3, "{side}: art width");
            assert!((unit * 2. - inset).abs() < 1e-3, "{side}: art origin");
        }
        // At the dock's 40 px a sprite pixel (1.5 units) is exactly 5 px.
        let (full, _) = fill_geometry(40.);
        assert!((full / 16. * 1.5 - 5.).abs() < 1e-3);
    }
    use gpui::{Context, Render, TestAppContext, Window, div};

    struct Roster(&'static str);
    impl Render for Roster {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Not `still`: the old idle bob only ran for avatars like this one.
            div().child(avatar("cat", 0x6f84a3, self.0, 48., false))
        }
    }

    fn holds_lease(status: &'static str, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| cx.set_reduce_motion(false));
        let (_view, cx) = cx.add_window_view(|_, _| Roster(status));
        cx.run_until_parked();
        cx.update(|_, cx| crate::pulse::running(cx))
    }

    #[gpui::test]
    fn an_idle_avatar_holds_no_lease(cx: &mut TestAppContext) {
        assert!(!holds_lease("idle", cx));
    }

    #[gpui::test]
    fn a_needs_you_avatar_holds_no_lease(cx: &mut TestAppContext) {
        assert!(!holds_lease("needs-you", cx));
    }

    #[gpui::test]
    fn a_working_avatar_leases_the_clock(cx: &mut TestAppContext) {
        assert!(holds_lease("working", cx));
    }
}
