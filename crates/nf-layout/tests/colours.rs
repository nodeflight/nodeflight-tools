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

//! Distances between the colours of the schedules, as seen with normal vision
//! and with colour blindness.

mod common;

use common::graph;
use nf_layout::{Background, ScheduleStyle};

type Vector = [f64; 3];

/// Maps linear RGB to what an eye without one kind of cone sees: Machado,
/// Oliveira and Fernandes (2009), severity 1.0.
const VISIONS: [(&str, [Vector; 3]); 4] = [
    (
        "normal",
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    ),
    (
        "deuteranopia",
        [
            [0.367_322, 0.860_646, -0.227_968],
            [0.280_085, 0.672_501, 0.047_413],
            [-0.011_820, 0.042_940, 0.968_881],
        ],
    ),
    (
        "protanopia",
        [
            [0.152_286, 1.052_583, -0.204_868],
            [0.114_503, 0.786_281, 0.099_216],
            [-0.003_882, -0.048_116, 1.051_998],
        ],
    ),
    (
        "tritanopia",
        [
            [1.255_528, -0.076_749, -0.178_779],
            [-0.078_411, 0.930_809, 0.147_602],
            [0.004_733, 0.691_367, 0.303_900],
        ],
    ),
];
/// Linear RGB to XYZ, relative to the white point D65.
const XYZ: [Vector; 3] = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175_0],
    [0.019_333_9, 0.119_192_0, 0.950_304_1],
];
const WHITE: Vector = [0.950_47, 1.0, 1.088_83];

fn apply(matrix: &[Vector; 3], vector: Vector) -> Vector {
    matrix.map(|row| row.iter().zip(vector).map(|(a, b)| a * b).sum())
}

fn linear(colour: [u8; 3]) -> Vector {
    colour.map(|value| {
        let value = f64::from(value) / 255.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// Contrast of WCAG 2.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let [a, b] = [a, b].map(|colour| apply(&XYZ, linear(colour))[1] + 0.05);
    a.max(b) / a.min(b)
}

/// Returns L*, a* and b* of a colour that a vision sees.
fn lab(colour: [u8; 3], vision: &[Vector; 3]) -> Vector {
    let seen = apply(vision, linear(colour)).map(|value| value.clamp(0.0, 1.0));
    let xyz = apply(&XYZ, seen);
    let [x, y, z] = [0, 1, 2].map(|i| {
        let ratio = xyz[i] / WHITE[i];
        if ratio > 216.0 / 24389.0 {
            ratio.cbrt()
        } else {
            (24389.0 / 27.0 * ratio + 16.0) / 116.0
        }
    });
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// Returns the colour difference CIEDE2000, with the names of its definition.
fn difference([l1, a1, b1]: Vector, [l2, a2, b2]: Vector) -> f64 {
    let weight = |c: f64| (c.powi(7) / (c.powi(7) + 25_f64.powi(7))).sqrt();
    let cosine = |degrees: f64| degrees.to_radians().cos();
    let g = 0.5 * (1.0 - weight(f64::midpoint(a1.hypot(b1), a2.hypot(b2))));
    let [a1, a2] = [a1, a2].map(|a| a * (1.0 + g));
    let [c1, c2] = [a1.hypot(b1), a2.hypot(b2)];
    let [h1, h2] = [b1.atan2(a1), b2.atan2(a2)].map(|h| h.to_degrees().rem_euclid(360.0));
    let is_grey = c1 * c2 == 0.0;
    let turn = if is_grey {
        0.0
    } else {
        (h2 - h1 + 180.0).rem_euclid(360.0) - 180.0
    };
    let hue = if is_grey { h1 + h2 } else { h1 + turn / 2.0 };
    let (l, c) = (f64::midpoint(l1, l2), f64::midpoint(c1, c2));
    let t =
        1.0 - 0.17 * cosine(hue - 30.0) + 0.24 * cosine(2.0 * hue) + 0.32 * cosine(3.0 * hue + 6.0)
            - 0.20 * cosine(4.0 * hue - 63.0);
    let light = (l - 50.0).powi(2);
    let dl = (l2 - l1) / (1.0 + 0.015 * light / (20.0 + light).sqrt());
    let dc = (c2 - c1) / (1.0 + 0.045 * c);
    let dh = 2.0 * (c1 * c2).sqrt() * (turn / 2.0).to_radians().sin() / (1.0 + 0.015 * c * t);
    let blue = ((hue.rem_euclid(360.0) - 275.0) / 25.0).powi(2);
    let rotation = -2.0 * weight(c) * (60.0 * (-blue).exp()).to_radians().sin();
    (dl * dl + dc * dc + dh * dh + rotation * dc * dh).sqrt()
}

/// Pairs of the test data of Sharma, Wu and Dalal (2005).
#[test]
fn difference_has_the_published_values() {
    for (a, b, expected) in [
        ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
        ([50.0, 2.5, 0.0], [50.0, 0.0, -2.5], 4.3065),
        ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
        (
            [60.2574, -34.0099, 36.2677],
            [60.4626, -34.1751, 39.4387],
            1.2644,
        ),
        (
            [22.7233, 20.0904, -46.6940],
            [23.0331, 14.9730, -42.5619],
            2.0373,
        ),
        (
            [2.0776, 0.0795, -1.1350],
            [0.9033, -0.0636, -0.5514],
            0.9082,
        ),
    ] {
        let found = difference(a, b);
        assert!((found - expected).abs() < 1e-4, "{found} {expected}");
    }
}

#[test]
fn schedules_stay_apart_with_colour_blindness() {
    let text: String = (0..8)
        .map(|i| format!("schedule s{i} priority=1\n"))
        .collect();
    let graph = graph(&text);
    for (background, block) in [
        (Background::Light, [0xff; 3]),
        (Background::Dark, [0x3c; 3]),
    ] {
        let colours: [[u8; 3]; 8] = std::array::from_fn(|i| {
            let style = ScheduleStyle::of(&graph, &format!("s{i}"));
            style.expect("graph has the schedule").colour(background)
        });
        for colour in colours {
            let contrast = contrast(colour, block);
            assert!(contrast >= 3.0, "{background:?} {colour:x?}: {contrast}");
        }
        for (name, vision) in &VISIONS {
            for (second, b) in colours.iter().enumerate() {
                for (first, a) in colours[..second].iter().enumerate() {
                    let found = difference(lab(*a, vision), lab(*b, vision));
                    // Most graphs have four schedules or fewer.
                    let least = if second < 4 { 20.0 } else { 12.0 };
                    assert!(
                        found >= least,
                        "{background:?} {name}, {first} and {second}: {found}"
                    );
                }
            }
        }
    }
}
