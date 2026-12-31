//! Fonts and spacing. egui ships Ubuntu Light and Hack, which look out of place on a
//! Mac. San Francisco is on every Mac but its licence forbids bundling it, so it is
//! read from the system at start. egui's own fonts stay as the fallback.

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

const SF_TEXT: &str = "/System/Library/Fonts/SFNS.ttf";
const SF_MONO: &str = "/System/Library/Fonts/SFNSMono.ttf";

fn put_first(fonts: &mut FontDefinitions, family: FontFamily, name: &str, path: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    fonts
        .font_data
        .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
    fonts
        .families
        .entry(family)
        .or_default()
        .insert(0, name.to_owned());
}

pub(crate) fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    put_first(&mut fonts, FontFamily::Proportional, "sf", SF_TEXT);
    put_first(&mut fonts, FontFamily::Monospace, "sf-mono", SF_MONO);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        use FontFamily::{Monospace, Proportional};
        style.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, Proportional)),
            (TextStyle::Body, FontId::new(13.5, Proportional)),
            (TextStyle::Button, FontId::new(12.5, Proportional)),
            (TextStyle::Small, FontId::new(11.5, Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 5.0);
        style.spacing.button_padding = egui::vec2(10.0, 3.0);
    });
}
