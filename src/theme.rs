use std::fs;

use eframe::egui;

pub(crate) fn install(ctx: &egui::Context) {
    install_chinese_font(ctx);
    install_compact_dark_theme(ctx);
}

fn install_chinese_font(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\Deng.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\simsunb.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
    ];

    let Some(font_data) = candidates.iter().find_map(|path| fs::read(path).ok()) else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "windows_chinese".to_owned(),
        egui::FontData::from_owned(font_data).into(),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "windows_chinese".to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, "windows_chinese".to_owned());
    ctx.set_fonts(fonts);
}

fn install_compact_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(13, 17, 22);
    visuals.window_fill = egui::Color32::from_rgb(17, 22, 28);
    visuals.extreme_bg_color = egui::Color32::from_rgb(9, 12, 16);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(28, 35, 43);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(39, 50, 60);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(45, 101, 84);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(7.0, 5.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.window_margin = egui::Margin::same(8);
    style.visuals.widgets.noninteractive.corner_radius = 6.into();
    style.visuals.widgets.inactive.corner_radius = 6.into();
    style.visuals.widgets.hovered.corner_radius = 6.into();
    style.visuals.widgets.active.corner_radius = 6.into();
    ctx.set_style(style);
}
