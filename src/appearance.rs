use super::*;
use std::fs;
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Clone, Copy)]
#[serde(default)]
pub(super) struct LayoutPrefs {
    pub dark: bool,
    pub focus: bool,
    pub mode: usize,
    pub split: f32,
    pub preview: f32,
}
impl Default for LayoutPrefs {
    fn default() -> Self {
        Self {
            dark: false,
            focus: false,
            mode: 0,
            split: 0.5,
            preview: 0.285,
        }
    }
}
impl LayoutPrefs {
    fn path() -> Option<PathBuf> {
        Some(crate::recovery::path()?.with_file_name("layout.json"))
    }
    pub(super) fn load(ctx: &Context) -> Self {
        let mut data: Self = Self::path()
            .and_then(|path| fs::read(path).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        data.mode = data.mode.min(3);
        data.split = data.split.clamp(0.15, 0.85);
        data.preview = data.preview.clamp(0.1, 0.9);
        ctx.data_mut(|d| d.insert_temp(Id::new("mask-split"), data.preview));
        data
    }
    pub(super) fn save(self) {
        if let Some(path) = Self::path() {
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
                if let Ok(file) = tempfile::NamedTempFile::new_in(dir) {
                    if serde_json::to_writer(&file, &self).is_ok() {
                        let _ = file.persist(path);
                    }
                }
            }
        }
    }
}
// Keep the material palette and images unchanged. Only recolor egui chrome.
fn night(c: Color32, text: bool) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let rgb = match (r, g, b) {
        (255, 255, 255) if text => [253, 254, 255],
        (255, 255, 255) => [30, 34, 43],
        (249, 250, 252) => [23, 26, 34],
        (241, 244, 249) => [43, 49, 61],
        (226, 239, 255) => [35, 65, 100],
        (222, 227, 235) => [65, 75, 91],
        (29, 35, 48) if text => [235, 240, 248],
        (81, 96, 117) => [176, 190, 211],
        (59, 73, 94) => [207, 217, 233],
        (246, 248, 251) => [35, 41, 52],
        (0, 98, 203) => [118, 188, 255],
        (248, 252, 255) => [248, 252, 255],
        (60, 60, 60) if !text => [235, 240, 248],
        (0, 96, 204) if text => [132, 199, 255],
        (0, 96, 204) => [8, 102, 210],
        (191, 233, 217) => [32, 102, 88],
        _ if text && r > 145 && g < 100 && b < 100 => [255, 139, 106],
        _ if text && r < 65 && (110..=165).contains(&g) && b < 135 => [89, 221, 173],
        _ if text && r.max(b).max(g) < 110 => [219, 229, 244],
        _ if !text && r > 208 && g > 208 && b > 208 => [52, 59, 73],
        _ => return c,
    };
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], a)
}
#[test]
fn controls_keep_text_and_symbols_readable_in_both_themes() {
    fn luminance(c: Color32) -> f32 {
        let channel = |v: u8| {
            let x = f32::from(v) / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }
    for dark in [false, true] {
        for (fg, bg, text) in [
            (WHITE, BLUE, true),
            (BLUE, PALE, true),
            (INK, WHITE, true),
            (MUTED, WHITE, true),
            (MUTED, SOFT, true),
            (MUTED, PALE, true),
            (chrome::SYMBOL, SOFT, false),
            (chrome::ACCENT_STROKE, PALE, false),
        ] {
            let a = luminance(if dark { night(fg, text) } else { fg });
            let b = luminance(if dark { night(bg, false) } else { bg });
            let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(
                contrast >= if text { 4.5 } else { 3.0 },
                "{fg:?} on {bg:?}, dark={dark}: {contrast}"
            );
        }
    }
}

#[test]
fn window_close_strokes_are_visible_on_the_dark_title_bar() {
    let ctx = Context::default();
    style(&ctx);
    let config = ctx.style();
    let widgets = &config.visuals.widgets;
    let background = night(widgets.open.weak_bg_fill, false);
    for state in [widgets.inactive, widgets.hovered, widgets.active] {
        let icon = night(state.fg_stroke.color, false);
        for (fg, bg) in icon.to_array()[..3].iter().zip(background.to_array()) {
            assert!(fg.saturating_sub(bg) >= 100);
        }
    }
}

impl Studio {
    pub fn shade(&self, shapes: &mut [ClippedPrimitive]) {
        if !self.layout.dark {
            return;
        }
        for shape in shapes {
            if let epaint::Primitive::Mesh(m) = &mut shape.primitive {
                if m.texture_id == TextureId::Managed(0) {
                    for v in &mut m.vertices {
                        v.color = night(v.color, v.uv != Pos2::ZERO);
                    }
                }
            }
        }
    }
    pub(super) fn persist_layout(&mut self, ctx: &Context) {
        let current = LayoutPrefs {
            mode: self.mode,
            split: self.split,
            preview: ctx
                .data(|d| d.get_temp(Id::new("mask-split")))
                .unwrap_or(self.layout.preview),
            ..self.layout
        };
        if current != self.persisted && !ctx.input(|i| i.pointer.primary_down()) {
            current.save();
            self.persisted = current;
        }
    }
    pub(super) fn quick_condition(&mut self, ui: &mut Ui) {
        let idx = self.index;
        let unit = self.p.die.axes()[2];
        let s = &mut self.p.steps[idx];
        if s.off || !(has_nm(&s.op) || s.op == "multi") {
            return;
        }
        let c = control::Control::get(s, unit);
        let original = self
            .saved
            .steps
            .get(idx)
            .filter(|a| a.op == s.op && a.name == s.name)
            .map(|a| control::Control::get(a, unit))
            .filter(|old| old.unit == c.unit && old.value != c.value);
        let label = match (c.unit, s.op.as_str()) {
            ("초", _) => "공정 시간",
            ("회", _) => "반복 횟수",
            (_, "etch" | "hole" | "wet" | "lateral" | "release") => "식각 깊이",
            (_, "cmp") if s.cmp_removal() => "제거 두께",
            (_, "recess") if !s.recess_target() => "제거 두께",
            (_, "cmp" | "fill" | "recess") => "목표 높이",
            _ => "막 두께",
        };
        ui.push_id(("pinned-condition", idx), |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 4.);
            ui.spacing_mut().button_padding.x = 4.;
            ui.horizontal(|ui| {
                ui.colored_label(
                    if original.is_some() { BLUE } else { INK },
                    RichText::new(label).font(bold(13.)),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let reset = ui.add_enabled(original.is_some(), Button::new("↺").small());
                    if let Some(old) = original {
                        if reset
                            .on_hover_text(format!("저장값 {} {} 복원", old.value, c.unit))
                            .clicked()
                        {
                            c.set(s, old.value);
                        }
                    }
                    quick_value(ui, s, c);
                });
            });
            if matches!(s.op.as_str(), "etch" | "hole") && s.physics() == 0 {
                conditions::number(ui, s, "selectivity", "하부 선택비", 0., 0., 1000.);
            }
        });
        ui.separator();
    }
}
pub(super) fn quick_value(ui: &mut Ui, s: &mut Step, c: control::Control) {
    let mut n = c.value;
    let lo = if c.unit == "초" && s.op != "multi" {
        0.001
    } else if c.unit == "nm" && matches!(s.op.as_str(), "cmp" | "recess") {
        0.
    } else {
        c.step
    };
    if ui
        .add_sized(
            [90., 33.],
            DragValue::new(&mut n)
                .update_while_editing(c.unit == "초" || c.unit == "회")
                .clamp_existing_to_range(false)
                .range(lo..=c.max)
                .max_decimals(if c.unit == "회" { 0 } else { 3 })
                .speed(c.step)
                .suffix(format!(" {}", c.unit)),
        )
        .changed()
    {
        c.set(s, n);
    }
}
pub(super) fn parameter(
    ui: &mut Ui,
    params: &mut std::collections::BTreeMap<String, f32>,
    key: &str,
    label: &str,
    base: f32,
) -> bool {
    let changed = params.get(key).is_some_and(|&v| v != base);
    if changed {
        if ui
            .add(Button::new(RichText::new(format!("↺ {label}")).color(BLUE)).frame(false))
            .on_hover_text(format!("기본값 {base} 복원"))
            .clicked()
        {
            params.remove(key);
            return true;
        }
    } else {
        ui.label(label);
    }
    false
}
