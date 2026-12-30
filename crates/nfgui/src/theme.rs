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

//! Colours of the light and the dark theme.

use eframe::egui::{Color32, Context, Stroke, Theme, Visuals};

/// Colours that differ from those of egui. The diagram and the panels take them from the
/// [`Visuals`] of the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Palette {
    text: Color32,
    /// Headings of sections, names of fields and notes.
    weak_text: Color32,
    warning: Color32,
    error: Color32,
    /// Edge of fields, boxes and buttons. A field has nearly the colour of the panel around it.
    edge: Color32,
    /// Fill of an entry or a button under the pointer. Entries have secondary texts.
    hovered: Color32,
    /// Fill while the button of the pointer is down.
    pressed: Color32,
}

impl Palette {
    const LIGHT: Self = Self {
        text: Color32::from_gray(50),
        weak_text: Color32::from_rgb(84, 87, 96),
        warning: Color32::from_rgb(156, 90, 0),
        error: Color32::from_rgb(190, 30, 30),
        edge: Color32::from_gray(168),
        hovered: Color32::from_gray(220),
        pressed: Color32::from_gray(206),
    };
    const DARK: Self = Self {
        text: Color32::from_gray(205),
        weak_text: Color32::from_rgb(161, 161, 171),
        warning: Color32::from_rgb(238, 178, 72),
        error: Color32::from_rgb(255, 120, 120),
        edge: Color32::from_gray(85),
        hovered: Color32::from_gray(56),
        pressed: Color32::from_gray(40),
    };

    fn of(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self::LIGHT,
            Theme::Dark => Self::DARK,
        }
    }

    fn apply(self, visuals: &mut Visuals) {
        visuals.widgets.noninteractive.fg_stroke.color = self.text;
        visuals.weak_text_color = Some(self.weak_text);
        visuals.warn_fg_color = self.warning;
        visuals.error_fg_color = self.error;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.edge);
        visuals.widgets.hovered.weak_bg_fill = self.hovered;
        visuals.widgets.active.weak_bg_fill = self.pressed;
    }
}

/// Gives both themes their colours. The choice between them stays as it is.
pub fn install(ctx: &Context) {
    for theme in [Theme::Light, Theme::Dark] {
        ctx.style_mut_of(theme, |style| Palette::of(theme).apply(&mut style.visuals));
    }
}

/// Colours of the signals of a row of a plot, by place. Their order keeps neighbors apart also
/// for eyes that do not tell every hue.
const SIGNALS_LIGHT: [Color32; 8] = [
    Color32::from_rgb(0x25, 0x7d, 0xe0),
    Color32::from_rgb(0xf4, 0x72, 0x30),
    Color32::from_rgb(0x00, 0xb8, 0x94),
    Color32::from_rgb(0xf2, 0xa6, 0x00),
    Color32::from_rgb(0xee, 0x7f, 0xac),
    Color32::from_rgb(0x00, 0x8a, 0x17),
    Color32::from_rgb(0x6a, 0x4c, 0xe2),
    Color32::from_rgb(0xec, 0x46, 0x47),
];
const SIGNALS_DARK: [Color32; 8] = [
    Color32::from_rgb(0x33, 0x8c, 0xed),
    Color32::from_rgb(0xe7, 0x66, 0x24),
    Color32::from_rgb(0x00, 0xa8, 0x88),
    Color32::from_rgb(0xd2, 0x8e, 0x05),
    Color32::from_rgb(0xe2, 0x4d, 0x8b),
    Color32::from_rgb(0x0a, 0xac, 0x23),
    Color32::from_rgb(0x98, 0x87, 0xef),
    Color32::from_rgb(0xeb, 0x62, 0x63),
];

/// Returns the colours of the signals of a row of a plot, by place. They are for lines, not
/// for texts.
pub fn signals(visuals: &Visuals) -> &'static [Color32; 8] {
    if visuals.dark_mode {
        &SIGNALS_DARK
    } else {
        &SIGNALS_LIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the contrast of two colours by the definition of WCAG 2, from 1 to 21.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |color: Color32| {
            let [red, green, blue] = [color.r(), color.g(), color.b()].map(|part| {
                let part = f32::from(part) / 255.0;
                match part <= 0.04045 {
                    true => part / 12.92,
                    false => ((part + 0.055) / 1.055).powf(2.4),
                }
            });
            0.2126 * red + 0.7152 * green + 0.0722 * blue
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn texts_are_legible_in_both_themes() {
        let ctx = Context::default();
        install(&ctx);
        for theme in [Theme::Light, Theme::Dark] {
            let style = ctx.style_of(theme);
            let visuals = &style.visuals;
            assert_eq!(visuals.dark_mode, theme == Theme::Dark);
            let of_panel = |text| contrast(text, visuals.panel_fill);
            let (text, weak) = (visuals.text_color(), visuals.weak_text_color());
            assert!(of_panel(text) > 1.5 * of_panel(weak), "{theme:?}");
            for (name, text) in [
                ("text", visuals.text_color()),
                ("weak text", visuals.weak_text_color()),
                ("warning", visuals.warn_fg_color),
                ("error", visuals.error_fg_color),
            ] {
                for (place, fill) in [
                    ("panel", visuals.panel_fill),
                    ("window", visuals.window_fill),
                    ("field", visuals.text_edit_bg_color()),
                ] {
                    let contrast = contrast(text, fill);
                    assert!(contrast >= 4.5, "{theme:?}: {name} on {place}: {contrast}");
                }
            }
        }
    }

    /// Entries of lists have secondary texts, and the catalog has the sign of a dangerous
    /// module.
    #[test]
    fn entries_are_legible_in_every_state() {
        let ctx = Context::default();
        install(&ctx);
        for theme in [Theme::Light, Theme::Dark] {
            let style = ctx.style_of(theme);
            let visuals = &style.visuals;
            let widgets = &visuals.widgets;
            for (state, look) in [
                ("hovered", &widgets.hovered),
                ("pressed", &widgets.active),
                ("open", &widgets.open),
            ] {
                let fill = look.weak_bg_fill;
                for (name, text, least) in [
                    ("text", look.text_color(), 4.5),
                    ("weak text", visuals.weak_text_color(), 4.5),
                    ("sign", visuals.warn_fg_color, 3.0),
                ] {
                    let contrast = contrast(text, fill);
                    assert!(
                        contrast >= least,
                        "{theme:?}: {name} on {state}: {contrast}"
                    );
                }
            }
            let (text, fill) = (visuals.selection.stroke.color, visuals.selection.bg_fill);
            let contrast = contrast(text, fill);
            assert!(contrast >= 4.5, "{theme:?}: text on selected: {contrast}");
        }
    }

    #[test]
    fn fields_have_an_edge_in_both_themes() {
        let ctx = Context::default();
        install(&ctx);
        for theme in [Theme::Light, Theme::Dark] {
            let style = ctx.style_of(theme);
            let visuals = &style.visuals;
            let edge = visuals.widgets.inactive.bg_stroke;
            assert!(edge.width >= 1.0);
            let contrast = contrast(edge.color, visuals.panel_fill);
            assert!(contrast >= 2.0, "{theme:?}: {contrast}");
        }
    }

    /// The name and the value of a signal are beside its line, so that a light colour is not
    /// the only sign.
    #[test]
    fn signals_differ_from_the_ground_and_from_each_other() {
        let ctx = Context::default();
        install(&ctx);
        for (theme, least) in [(Theme::Light, 2.0), (Theme::Dark, 4.5)] {
            let style = ctx.style_of(theme);
            let colors = signals(&style.visuals);
            for (place, color) in colors.iter().enumerate() {
                let contrast = contrast(*color, style.visuals.extreme_bg_color);
                assert!(contrast >= least, "{theme:?}: {place}: {contrast}");
                assert!(!colors[..place].contains(color), "{theme:?}: {place}");
            }
        }
    }
}
