//! Cards: the framed grounds that hold one thing on a page or in a chat (an
//! agent, a finding, a plan, the user's own words), with one look wherever
//! they show.

use super::{CARD_RADIUS, Canvas, Palette, Rect, Rgb, mix, rect_px};

/// How thick a card's border is, logical pixels: a hairline.
const CARD_BORDER: f32 = 1.0;
/// How thick the border of a card that waits on the user is.
const WAITS_BORDER: f32 = 2.0;
/// How much of the warning colour tints the card of something that waits on
/// the user, as a status pill's ground.
const WAITS_TINT: f32 = 0.12;
/// How much of the accent tints the ground of the user's own words, as a
/// comment's card in a diff.
const COMMENT_TINT: f32 = 0.1;
/// How wide the stripe down the left of the user's words is.
const STRIPE: f32 = 2.0;

/// The ground of the user's own words: a comment on a finding, a line in a
/// chat.
pub(super) fn comment_ground(p: &Palette) -> Rgb {
    mix(p.background, p.accent, COMMENT_TINT)
}

/// The ground of the user's words under the pointer: twice the tint.
pub(super) fn comment_lit(p: &Palette) -> Rgb {
    mix(p.background, p.accent, 2.0 * COMMENT_TINT)
}

/// The stripe down the left of the user's words.
pub(super) fn comment_stripe(p: &Palette) -> Rgb {
    p.accent
}

/// A card's frame on `c` at `rect`: a hairline border round the ground, as
/// the agent and file cards have it.
pub(super) fn card_frame(c: &mut Canvas, rect: Rect, scale: f64, p: &Palette) {
    framed(
        c,
        rect,
        scale,
        (CARD_BORDER, p.border_variant, p.background),
    );
}

/// A frame round a group of rows on `c` at `rect`: a card's hairline with no
/// ground of its own, so its rows light under the pointer as on the page.
pub(super) fn group_frame(c: &mut Canvas, rect: Rect, scale: f64, p: &Palette) {
    let s = scale as f32;
    let (x, y, w, h) = rect_px(rect, scale);
    let b = (CARD_BORDER * s).round().max(1.0);
    c.rounded(x, y, w, h, CARD_RADIUS * s, p.border_variant);
    c.rounded(
        x + b,
        y + b,
        w - 2.0 * b,
        h - 2.0 * b,
        CARD_RADIUS * s - b,
        p.elevated,
    );
}

/// The ground of the card of something that waits on the user.
pub(super) fn waits_ground(p: &Palette) -> Rgb {
    mix(p.background, p.warning, WAITS_TINT)
}

/// The frame of the card of something that waits on the user: a border
/// twice as thick in the warning colour round a ground tinted with it, so it
/// shows from across the page.
pub(super) fn waits_frame(c: &mut Canvas, rect: Rect, scale: f64, p: &Palette) {
    framed(c, rect, scale, (WAITS_BORDER, p.warning, waits_ground(p)));
}

/// The user's own words' ground on `c` at `rect`: `ground` (`comment_ground`,
/// or a lit one under the pointer) with the accent stripe down its left.
pub(super) fn your_words(c: &mut Canvas, rect: Rect, ground: Rgb, scale: f64, p: &Palette) {
    let s = scale as f32;
    let (x, y, w, h) = rect_px(rect, scale);
    let r = CARD_RADIUS * s;
    c.rounded(x, y, w, h, r, ground);
    c.clipped(
        x as i32,
        y as i32,
        (STRIPE * s).round().max(1.0) as i32,
        h as i32,
        |c| c.rounded(x, y, w, h, r, comment_stripe(p)),
    );
}

/// A card's frame on `c` at `rect`, its border `width` logical pixels in
/// `border` round its `ground`.
fn framed(c: &mut Canvas, rect: Rect, scale: f64, (width, border, ground): (f32, Rgb, Rgb)) {
    let s = scale as f32;
    let (x, y, w, h) = rect_px(rect, scale);
    let b = (width * s).round().max(1.0);
    c.rounded(x, y, w, h, CARD_RADIUS * s, border);
    c.rounded(
        x + b,
        y + b,
        w - 2.0 * b,
        h - 2.0 * b,
        CARD_RADIUS * s - b,
        ground,
    );
}
