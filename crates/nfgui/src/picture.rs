// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Pictures of the window for AI clients.
//!
//! The renderer reads the pixels of a frame of the window itself, so no other window and
//! nothing of the desktop is in a picture. The thread of the call scales and encodes it.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};

use eframe::egui::{Color32, ColorImage, Context, Rect};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::imageops::{self, FilterType as Scaling};
use image::{ExtendedColorType, ImageEncoder, RgbImage};
use nf_mcp::Picture;

/// Largest side of a picture in pixels. Models scale down what is larger, with less care for
/// texts.
const LIMIT: u32 = 1568;
/// Frames that a dialog and the graph need to find their places.
const FRAMES: u32 = 3;
/// Time in seconds in which a new dialog, menu or panel is half transparent.
const FADE: f64 = 0.2;

/// What the window gives to a call for a picture.
pub enum Shot {
    Taken(Arc<ColorImage>),
    /// The user sees no frame of the window.
    Hidden,
}

/// Call for a picture that the window has taken on. It ends without an answer when the
/// access ends.
#[derive(Debug)]
pub enum DueShot {
    /// No frame has begun since the call.
    New(Sender<Shot>),
    /// The first frame was at a time of the window, and there were some since then.
    Settling {
        answer: Sender<Shot>,
        since: f64,
        frames: u32,
    },
    /// The renderer has the way back until it has read the pixels.
    Taken(Weak<Sender<Shot>>),
}

impl DueShot {
    /// Returns a call, and the end where the picture arrives.
    pub fn new() -> (Self, Receiver<Shot>) {
        let (answer, picture) = channel();
        (Self::New(answer), picture)
    }

    /// Takes note of a frame. Once the next one shows the state of the call without a
    /// movement, the renderer reads it, and the places `private` are covered. Returns `None`
    /// when nothing more is to do.
    pub fn follow(self, ctx: &Context, now: f64, private: &[Rect]) -> Option<Self> {
        let (answer, since, frames) = match self {
            Self::New(answer) => (answer, now, 1),
            Self::Settling {
                answer,
                since,
                frames,
            } => (answer, since, frames + 1),
            // Some renderers finish with a later frame.
            Self::Taken(answer) => {
                return (answer.strong_count() > 0).then_some(Self::Taken(answer));
            }
        };
        if frames < FRAMES || now - since < FADE {
            return Some(Self::Settling {
                answer,
                since,
                frames,
            });
        }
        let answer = Arc::new(answer);
        let taken = Self::Taken(Arc::downgrade(&answer));
        let scale = ctx.pixels_per_point();
        let private: Vec<Rect> = private.iter().map(|place| *place * scale).collect();
        ctx.request_screenshot(move |image| {
            let mut image = image;
            cover(Arc::make_mut(&mut image), &private);
            // The call can have given up.
            let _ = answer.send(Shot::Taken(image));
        });
        Some(taken)
    }

    /// Answers that there is no frame to read.
    pub fn refuse(self) {
        match self {
            Self::New(answer) | Self::Settling { answer, .. } => {
                let _ = answer.send(Shot::Hidden);
            }
            Self::Taken(_) => {}
        }
    }
}

/// Paints over places of an image, given in its pixels.
fn cover(image: &mut ColorImage, places: &[Rect]) {
    let width = image.width();
    for place in places {
        let columns = [place.left().floor(), place.right().ceil()];
        // A cast of a number below zero gives zero.
        let [left, right] = columns.map(|x| (x as usize).min(width));
        let rows = image.pixels_mut().chunks_exact_mut(width.max(1));
        let rows = rows.take(place.bottom().ceil() as usize);
        for row in rows.skip(place.top().floor() as usize) {
            row[left..right.max(left)].fill(Color32::GRAY);
        }
    }
}

/// Returns the size of a picture with a window of `size`, which is scaled down only.
fn scaled([width, height]: [u32; 2]) -> [u32; 2] {
    let longest = width.max(height);
    if longest <= LIMIT {
        return [width, height];
    }
    let scale = f64::from(LIMIT) / f64::from(longest);
    [width, height].map(|side| ((f64::from(side) * scale).round() as u32).max(1))
}

/// Scales and encodes what the renderer has read. `None` for an image without pixels.
pub fn encode(image: &ColorImage) -> Option<Picture> {
    let window = [
        u32::try_from(image.width()).ok()?,
        u32::try_from(image.height()).ok()?,
    ];
    let size = scaled(window);
    // The window has no transparent parts.
    let pixels = image.pixels().iter();
    let pixels = pixels.flat_map(|color| [color.r(), color.g(), color.b()]);
    let mut pixels = RgbImage::from_raw(window[0], window[1], pixels.collect())?;
    if size != window {
        pixels = imageops::resize(&pixels, size[0], size[1], Scaling::Lanczos3);
    }
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Default, FilterType::Adaptive)
        .write_image(&pixels, size[0], size[1], ExtendedColorType::Rgb8)
        .ok()?;
    Some(Picture { png, size, window })
}

#[cfg(test)]
mod tests {
    use eframe::egui::Color32;

    use super::*;

    #[test]
    fn a_large_window_is_scaled_down_with_its_proportions() {
        for (window, expected) in [
            ([1200, 760], [1200, 760]),
            ([1568, 1568], [1568, 1568]),
            ([3136, 1000], [1568, 500]),
            ([1000, 3136], [500, 1568]),
            ([3840, 2160], [1568, 882]),
            ([9000, 1], [1568, 1]),
        ] {
            assert_eq!(scaled(window), expected);
        }
    }

    #[test]
    fn a_picture_has_the_colors_of_the_window() {
        let mut pixels = vec![Color32::from_rgb(10, 200, 30); 40 * 2000];
        pixels[..20 * 2000].fill(Color32::from_rgb(250, 0, 90));
        let image = ColorImage::new([2000, 40], pixels);
        let picture = encode(&image).expect("image has pixels");
        assert_eq!((picture.size, picture.window), ([1568, 31], [2000, 40]));
        let read = image::load_from_memory(&picture.png).expect("picture is a PNG");
        let read = read.to_rgb8();
        assert_eq!(read.dimensions(), (1568, 31));
        assert_eq!(read.get_pixel(700, 2).0, [250, 0, 90]);
        assert_eq!(read.get_pixel(700, 28).0, [10, 200, 30]);
    }

    #[test]
    fn a_picture_covers_places_also_beyond_its_sides() {
        let (own, covered) = (Color32::WHITE, Color32::GRAY);
        let mut image = ColorImage::filled([4, 3], own);
        let place = |x, y| Rect::from_x_y_ranges(x, y);
        cover(&mut image, &[place(1.5..=2.5, 1.0..=2.0)]);
        let covered_row = [own, covered, covered, own];
        let expected = [[own; 4], covered_row, [own; 4]].concat();
        assert_eq!(image.pixels(), expected);
        cover(
            &mut image,
            &[place(-5.0..=9.0, -5.0..=9.0), place(7.0..=9.0, 5.0..=6.0)],
        );
        assert_eq!(image.pixels(), [covered; 12]);
    }

    #[test]
    fn a_picture_waits_for_frames_and_for_the_end_of_a_fade() {
        let ready = |times: &[f64]| {
            let ctx = Context::default();
            let (due, _picture) = DueShot::new();
            let mut due = Some(due);
            let states = times.iter().map(|time| {
                due = due.take().and_then(|due| due.follow(&ctx, *time, &[]));
                matches!(due, Some(DueShot::Taken(_)))
            });
            states.collect::<Vec<_>>()
        };
        assert_eq!(ready(&[5.0, 5.1, 5.15, 5.21]), [false, false, false, true]);
        // Slow frames.
        assert_eq!(ready(&[5.0, 6.0, 7.0]), [false, false, true]);
    }
}
