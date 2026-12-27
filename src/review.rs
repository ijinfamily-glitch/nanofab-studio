use super::*;
use crate::audit::{self, Finding, Net};
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize)]
struct Bookmark {
    cam: Camera,
    #[serde(default)]
    opacity: Option<Vec<u8>>,
    s: Slice,
    ab: Option<[usize; 4]>,
    zoom: f32,
    pan: [f32; 2],
    dims: [usize; 2],
    unit: f32,
    #[serde(default)]
    pitch: Option<[f32; 3]>,
}
pub(super) fn move_section(s: &mut Slice, ab: &mut Option<[usize; 4]>, old: &Die, new: &Die) {
    if old.axes() != new.axes() {
        return;
    }
    let delta: [isize; 2] = std::array::from_fn(|i| {
        ((old.origin[i] - new.origin[i]) / crate::grid::ticks(old.axes()[i]).max(1) as i64) as isize
    });
    let dims = [new.w, new.d];
    if s.axis < 2 {
        s.pos = s
            .pos
            .saturating_add_signed(delta[s.axis])
            .min(dims[s.axis].saturating_sub(1));
    }
    if let Some(line) = ab {
        for (i, x) in line.iter_mut().enumerate() {
            if let Some(n) = x
                .checked_add_signed(delta[i % 2])
                .filter(|n| *n < dims[i % 2])
            {
                *x = n;
            } else {
                *ab = None;
                return;
            }
        }
    }
}
pub(super) fn move_bookmarks(p: &mut Project, new: &Die) {
    if new == &p.die {
        return;
    }
    let Some(value) = p.extra.get_mut("nativeBookmarks") else {
        return;
    };
    let Ok(mut marks) = serde_json::from_value::<Vec<Bookmark>>(value.clone()) else {
        return;
    };
    for m in &mut marks {
        if m.dims == [p.die.w, p.die.d] && m.pitch.unwrap_or([m.unit; 3]) == new.axes() {
            move_section(&mut m.s, &mut m.ab, &p.die, new);
            m.dims = [new.w, new.d];
        }
    }
    *value = serde_json::json!(marks);
}
#[derive(Default)]
pub(super) struct Review {
    pub dims: Option<(usize, usize, [f32; 3])>,
    pub findings: Vec<Finding>,
    pub marker: Option<[usize; 3]>,
    pub nets: Vec<Net>,
    pub box_xy: Option<[usize; 4]>,
    pub box_mode: bool,
    pub start: Option<[usize; 2]>,
    pub compare: Vec<Plane>,
    pub limit: f32,
    pub material: usize,
    pub auto: bool,
    pub integrated: bool,
    pub electrodes: Option<[u8; 2]>,
    pub pair: Option<[u8; 2]>,
}
impl Review {
    pub fn dimensions_changed(&mut self) {
        // Coordinate-dependent findings and nets expire on resize. Physical
        // thresholds and material selections remain valid on the new grid.
        *self = Self {
            material: self.material,
            limit: self.limit,
            integrated: self.integrated,
            electrodes: self.electrodes,
            pair: self.pair,
            ..Default::default()
        };
    }
    pub fn clear(&mut self) {
        self.findings.clear();
        self.marker = None;
    }
}
impl Studio {
    pub(super) fn focus_location(&mut self, xyz: [usize; 3], v: &Volume) {
        self.review.marker = Some(xyz);
        self.review.box_xy = None;
        self.mode = 0;
        self.set_line(None);
        self.slice.axis = 1;
        self.slice.pos = xyz[1].min(v.d - 1);
        self.slice.cut = true;
        self.cam = Camera::default();
        self.section_pan = Vec2::ZERO;
        self.section_zoom = 1.;
    }
    pub(super) fn finding_ui(&mut self, ui: &mut Ui, v: &Volume) {
        if self.review.findings.is_empty() {
            return;
        }
        let rows = &self.review.findings;
        let bad = rows.iter().filter(|r| r.bad).count();
        ui.label(title(format!("{}곳 · 확인 필요 {bad}", rows.len())));
        let merged = rows
            .iter()
            .filter(|r| r.label.starts_with("홀 합병"))
            .count();
        if merged > 0 {
            ui.colored_label(Color32::DARK_RED, format!("합병된 위치 {merged}곳"));
        }
        let mut goto = None;
        ScrollArea::vertical()
            .id_salt("results")
            .max_height(203.)
            .show_rows(ui, 67., rows.len(), |ui, range| {
                for i in range {
                    let f = &rows[i];
                    let color = if f.bad {
                        Color32::from_rgb(192, 47, 65)
                    } else {
                        BLUE
                    };
                    if ui
                        .add_sized(
                            [ui.available_width() - 4., 66.],
                            Button::new(RichText::new(f.text(v)).size(12.).color(color))
                                .corner_radius(6),
                        )
                        .clicked()
                    {
                        goto = Some(f.xyz);
                    }
                }
            });
        if ui.link("모든 위치 CSV 저장").clicked() {
            if let Some(path) = dialog(Some("inspection.csv"), "csv") {
                use std::fmt::Write;
                let mut out = String::from(
                    "\u{feff}X_nm,Y_nm,Z_nm,status,top_nm,mid_nm,bottom_nm,depth_nm,angle_deg\n",
                );
                for f in rows {
                    let [x, y, z] = v.position_nm(f.xyz);
                    let _ = write!(out, "{x},{y},{z},{}", f.label);
                    if let Some(h) = &f.hole {
                        let [a, b, c] = h.cd;
                        let _ = writeln!(out, ",{a},{b},{c},{},{}", h.depth, h.angle);
                    } else {
                        out.push_str(",,,,,\n");
                    }
                }
                self.message(
                    std::fs::write(path, out)
                        .map(|_| "검사표 저장 완료".into())
                        .map_err(|e| e.to_string()),
                )
            }
        }
        if let Some(pt) = goto {
            self.focus_location(pt, v)
        }
    }
    pub(super) fn electrical(&mut self, ui: &mut Ui, v: &Volume) {
        ui.collapsing("절연막 두께 · 배선 규칙", |ui| {
            if v.materials.kind(self.review.material) != Kind::Insulator {
                self.review.material = 2;
            }
            ui.horizontal(|ui| {
                ComboBox::from_id_salt("insulator")
                    .width(74.)
                    .selected_text(v.materials.name(self.review.material))
                    .show_ui(ui, |ui| {
                        for i in (1..v.materials.len())
                            .filter(|&i| v.materials.kind(i) == Kind::Insulator)
                        {
                            ui.selectable_value(&mut self.review.material, i, v.materials.name(i));
                        }
                    });
                ui.add(
                    DragValue::new(&mut self.review.limit)
                        .range(0.0..=10000.)
                        .suffix(" nm"),
                );
            });
            if ui.button("최소 수직 두께 검사").clicked() {
                self.report.clear();
                self.review.clear();
                if let Some(f) = audit::thinnest(v, self.review.material as u8, self.review.limit) {
                    self.review.findings.push(f);
                } else {
                    self.report.push("해당 막이 없습니다".into());
                }
            }
            ui.label(sub("단면에서 두 도체를 선택한 뒤 예상 연결을 등록하세요."));
            ui.horizontal(|ui| {
                for (text, expected) in [("+ 연결", true), ("+ 분리", false)] {
                    if ui
                        .add_enabled(
                            self.points.len() == 2 && self.review.nets.len() < 64,
                            Button::new(text),
                        )
                        .clicked()
                    {
                        let plane = Plane {
                            s: self.slice,
                            ab: self.ab,
                        };
                        let [a, b] = self.point_cells.map(|[x, y]| plane.xyz(x, y));
                        if [a, b].iter().all(|&[x, y, z]| {
                            x < v.w && y < v.d && crate::inspect::conductive(v, v.at(x, y, z))
                        }) && a != b
                        {
                            self.review.nets.push(Net { a, b, expected });
                            self.report.clear();
                            self.review.clear();
                            self.review.findings = audit::wiring(v, &self.review.nets);
                        } else {
                            self.report = vec!["서로 다른 도체 위치를 선택하세요".into()];
                        }
                    }
                }
            });
            ui.checkbox(&mut self.review.auto, "단계 이동 시 배선 자동 검사");
            ui.horizontal(|ui| {
                if ui
                    .button(format!("{}쌍 검사", self.review.nets.len()))
                    .clicked()
                {
                    self.report.clear();
                    self.review.clear();
                    self.review.findings = audit::wiring(v, &self.review.nets)
                }
                if ui.button("규칙 지우기").clicked() {
                    self.review.nets.clear();
                    self.review.clear();
                }
            });
        });
    }
    pub(super) fn view_tools(&mut self, ui: &mut Ui, v: &Volume) {
        ui.collapsing("시점 저장 · 다중 단면", |ui| {
            let mut marks: Vec<Bookmark> = self
                .p
                .extra
                .get("nativeBookmarks")
                .and_then(|j| serde_json::from_value(j.clone()).ok())
                .unwrap_or_default();
            let mut changed = false;
            if ui
                .add_enabled(marks.len() < 12, Button::new("현재 시점과 단면 저장"))
                .clicked()
            {
                marks.push(Bookmark {
                    cam: self.cam,
                    opacity: Some(self.opacity.to_vec()),
                    s: self.slice,
                    ab: self.ab,
                    zoom: self.section_zoom,
                    pan: self.section_pan.into(),
                    dims: [v.w, v.d],
                    unit: v.unit,
                    pitch: Some(v.pitch),
                });
                changed = true;
            }
            let mut del = None;
            for (i, m) in marks.iter().enumerate() {
                ui.horizontal(|ui| {
                    let valid = m.dims == [v.w, v.d]
                        && m.pitch.unwrap_or([m.unit; 3]) == v.pitch
                        && m.s.axis < 3
                        && m.ab.is_none_or(|[x, y, a, b]| {
                            (x, y) != (a, b) && x.max(a) < v.w && y.max(b) < v.d
                        })
                        && (0.25..=25.).contains(&m.cam.zoom)
                        && (1.0..=200.).contains(&m.zoom)
                        && m.cam.pan.iter().chain(m.pan.iter()).all(|x| x.abs() < 1e5);
                    if ui
                        .add_enabled(
                            valid,
                            Button::new(format!(
                                "시점 {} · {}",
                                i + 1,
                                if m.ab.is_some() {
                                    "A → B"
                                } else {
                                    ["YZ", "XZ", "XY"][m.s.axis.min(2)]
                                }
                            )),
                        )
                        .clicked()
                    {
                        self.set_line(m.ab);
                        self.cam = m.cam;
                        if let Some(opacity) = &m.opacity {
                            self.opacity = std::array::from_fn(|i| {
                                opacity.get(i).copied().unwrap_or(100).clamp(1, 100)
                            });
                            if let Some(ws) = &mut self.view {
                                ws.mesh = None;
                                ws.frame = None;
                            }
                        }
                        self.slice = m.s;
                        self.slice.pos = self.slice.pos.min(self.slice.dims(v)[m.s.axis] - 1);
                        self.section_pan = m.pan.into();
                        self.section_zoom = m.zoom;
                        self.review.box_xy = None;
                    }
                    if ui.small_button("삭제").clicked() {
                        del = Some(i)
                    }
                });
            }
            if let Some(i) = del {
                marks.remove(i);
                changed = true;
            }
            if changed {
                self.p
                    .extra
                    .insert("nativeBookmarks".into(), serde_json::json!(marks));
            }
            if ui
                .add_enabled(
                    self.review.compare.len() < 4,
                    Button::new("현재 단면 비교창에 추가"),
                )
                .clicked()
            {
                self.review.compare.push(Plane {
                    s: self.slice,
                    ab: self.ab,
                });
            }
            if !self.review.compare.is_empty() && ui.link("비교창 모두 닫기").clicked() {
                self.review.compare.clear();
            }
        });
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.review.box_mode, "3D 영역 지정")
                .on_hover_text("아래 평면도에서 대각선의 두 점을 선택합니다")
                .clicked()
            {
                self.review.box_mode = !self.review.box_mode;
                self.review.start = None;
                self.anchor = None;
            }
            if self.review.box_xy.is_some() && ui.link("전체 복원").clicked() {
                self.review.box_xy = None;
                self.cam = Camera::default();
            }
        });
    }
    pub(super) fn comparisons(&mut self, ctx: &Context) {
        let Some(ws) = &mut self.view else { return };
        for slot in &mut ws.comparisons[self.review.compare.len()..] {
            *slot = None;
        }
        let v = &ws.v;
        let mut close = None;
        for (i, &s) in self.review.compare.iter().enumerate() {
            let mut open = true;
            let name = if s.ab.is_some() {
                "A → B".into()
            } else {
                format!(
                    "{}  {} nm",
                    ["YZ", "XZ", "XY"][s.s.axis],
                    v.coordinate(s.s.axis, s.s.pos)
                )
            };
            Window::new(format!("단면 {}  ·  {name}", i + 1))
                .id(Id::new(("compare", i)))
                .open(&mut open)
                .default_pos(pos2(
                    220. + (i % 2) as f32 * 344.,
                    120. + (i / 2) as f32 * 264.,
                ))
                .default_size(vec2(316., 205.))
                .show(ctx, |ui| {
                    let (nx, ny) = s.size(v);
                    let (space, _) = ui.allocate_exact_size(
                        ui.available_size().max(vec2(100., 70.)),
                        Sense::hover(),
                    );
                    let [a, b] = s.spacing(v);
                    let extent = vec2(nx as f32 * a, ny as f32 * b);
                    let r = Rect::from_center_size(
                        space.center(),
                        extent * (space.size() / extent).min_elem(),
                    );
                    let [w, h] =
                        [r.width(), r.height()].map(|a| (a.ceil() as usize).clamp(1, 1200));
                    let slot = &mut ws.comparisons[i];
                    if slot
                        .as_ref()
                        .is_none_or(|(key, t)| *key != s || t.size() != [w, h])
                    {
                        let mut im = ColorImage::new([w, h], SOFT);
                        for (k, p) in im.pixels.iter_mut().enumerate() {
                            let m =
                                s.s.visible(s.raw(v, (k % w) * nx / w, (h - 1 - k / w) * ny / h));
                            if m != 0 {
                                *p = v.materials.color(m);
                            }
                        }
                        *slot = Some((
                            s,
                            ctx.load_texture("comparison", im, TextureOptions::NEAREST),
                        ));
                    }
                    let (_, tex) = slot.as_ref().unwrap();
                    ui.painter().image(
                        tex.id(),
                        r,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        WHITE,
                    );
                });
            if !open {
                close = Some(i)
            }
        }
        if let Some(i) = close {
            self.review.compare.remove(i);
        }
    }
}

#[test]
fn section_stays_in_place_during_growth_and_undo() {
    let p = Project::automatic_example(0);
    let d = p.die.expanded([5, 9, 0, 0]).unwrap();
    let mut s = Slice {
        axis: 1,
        pos: 12,
        ..Default::default()
    };
    let mut ab = Some([0, 2, 12, 30]);
    move_section(&mut s, &mut ab, &p.die, &d);
    assert_eq!((s.pos, ab), (21, Some([5, 11, 17, 39])));
    move_section(&mut s, &mut ab, &d, &p.die);
    assert_eq!((s.pos, ab), (12, Some([0, 2, 12, 30])));
}
