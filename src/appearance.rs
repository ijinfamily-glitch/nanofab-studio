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
        (103, 114, 134) => [167, 181, 202],
        (0, 111, 242) if text => [105, 181, 255],
        (191, 233, 217) => [32, 102, 88],
        _ if text && r > 145 && g < 100 && b < 100 => [255, 139, 106],
        _ if text && r < 65 && (110..=165).contains(&g) && b < 135 => [89, 221, 173],
        _ if text && r.max(b).max(g) < 110 => [219, 229, 244],
        _ if !text && r > 208 && g > 208 && b > 208 => [52, 59, 73],
        _ => return c,
    };
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], a)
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
        let c = design::Control::get(s, unit);
        let original = self
            .saved
            .steps
            .get(idx)
            .filter(|a| a.op == s.op && a.name == s.name)
            .map(|a| design::Control::get(a, unit))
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
                    let mut n = c.value;
                    let lo = if c.unit == "nm" && matches!(s.op.as_str(), "cmp" | "recess") {
                        0.
                    } else {
                        c.step
                    };
                    if ui
                        .add_sized(
                            [90., 33.],
                            DragValue::new(&mut n)
                                .update_while_editing(false)
                                .clamp_existing_to_range(false)
                                .range(lo..=c.max)
                                .speed(c.step)
                                .suffix(format!(" {}", c.unit)),
                        )
                        .changed()
                    {
                        c.set(s, n);
                    }
                });
            });
            if matches!(s.op.as_str(), "etch" | "hole") && s.physics() == 0 {
                conditions::number(ui, s, "selectivity", "하부 선택비", 0., 0., 1000.);
            }
        });
        ui.separator();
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
pub(super) fn tool_button(ui: &mut Ui, label: &str, icon: usize) -> Response {
    let response = button(ui, &format!("     {label}"), false);
    let p = ui.painter();
    let a = response.rect.left_center() + vec2(ui.spacing().button_padding.x + 5., 0.);
    let stroke = Stroke::new(1.5, if response.hovered() { BLUE } else { MUTED });
    match icon {
        0 => {
            p.rect_stroke(
                Rect::from_center_size(a, Vec2::splat(12.)),
                2,
                stroke,
                StrokeKind::Inside,
            );
            for u in [Vec2::X, Vec2::Y] {
                p.line_segment([a - u * 5., a + u * 5.], stroke);
            }
        }
        1 => {
            p.circle_stroke(a - vec2(1.5, 1.5), 4.5, stroke);
            p.line_segment([a + vec2(2., 2.), a + vec2(6., 6.)], stroke);
        }
        _ => {
            let dir = if icon == 2 { -1. } else { 1. };
            let q = |x: f32, y: f32| a + vec2(x * dir, y);
            p.add(Shape::line(
                vec![q(-4., 5.), q(-5., 1.), q(-4., -2.), q(-2., -3.), q(6., -3.)],
                stroke,
            ));
            p.add(Shape::line(vec![q(2., -7.), q(6., -3.), q(2., 1.)], stroke));
        }
    }
    response
}
