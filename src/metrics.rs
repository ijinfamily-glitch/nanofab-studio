use super::*;
use crate::audit::{self, Finding, Net};

pub(super) struct Rules {
    pub nets: Vec<Net>,
    pub film: Option<(u8, f32)>,
    pub pair: Option<[u8; 2]>,
}
#[derive(Default)]
pub(super) struct Report {
    pub findings: Vec<Finding>,
    pub notes: Vec<String>,
    pub contact: Option<([u8; 2], f64)>,
}
impl Rules {
    pub fn check(self, v: &Volume, o: &outcome::Outcome, measured: bool) -> Report {
        let mut report = Report::default();
        if let Some(pair) = self.pair {
            report.contact = Some((pair, contact_area(v, pair)));
        }
        let Some((mat, limit)) = self.film else {
            return report;
        };
        let rows = &mut report.findings;
        if self.nets.is_empty() {
            report
                .notes
                .push("배선 미검사 · 연결 규칙을 등록하세요".into());
        } else {
            rows.extend(audit::wiring(v, &self.nets));
        }
        if limit <= 0. {
            report.notes.push("절연막 두께 기준 미설정".into());
        } else if let Some(f) = audit::thinnest(v, mat, limit) {
            rows.push(f);
        } else {
            report.notes.push("선택한 절연막 없음".into());
        }
        match crate::compressed::void_report(v) {
            Ok((count, _, Some(xyz))) => rows.push(Finding {
                xyz,
                label: format!("밀폐 공극 · {count} 복셀"),
                bad: true,
                hole: None,
            }),
            Ok(_) => report.notes.push("밀폐 공극 없음".into()),
            Err(e) => report.notes.push(format!("공극 미검사 · {e}")),
        }
        if !measured {
            report
                .notes
                .push("단계 변화 미검사 · 전후 비교에서 확인".into());
        }
        if let Some(xyz) = o.site.filter(|site| {
            !o.text.is_empty()
                && !rows
                    .iter()
                    .any(|r| r.xyz == *site && r.label.starts_with("밀폐 공극"))
        }) {
            rows.push(Finding {
                xyz,
                label: o.text.replace('\n', " · "),
                bad: true,
                hole: None,
            });
        }
        for r in o.apertures.rows.iter().filter(|r| r.hit < r.area).take(256) {
            rows.push(Finding {
                xyz: r.site,
                label: format!("개구 #{} · 미도달 {}칸", r.id, r.area - r.hit),
                bad: true,
                hole: None,
            });
        }
        if o.apertures.counts[0] + o.apertures.counts[1] > 256 {
            report.notes.push("미도달 위치 앞 256개 표시".into());
        }
        report
    }
}
// Each face between different materials is counted exactly once. Cache the
// number of matching side faces for repeated pairs of vertical stacks.
fn contact_area(v: &Volume, [a, b]: [u8; 2]) -> f64 {
    if a == b {
        return 0.;
    }
    let touches = |x: u8, y: u8| (x == a && y == b) || (x == b && y == a);
    let vertical: Vec<_> = v
        .stacks
        .iter()
        .map(|c| c.windows(2).filter(|p| touches(p[0], p[1])).count())
        .collect();
    let mut cache = std::collections::HashMap::new();
    let mut counts = [0u64; 3];
    for (i, &id) in v.ids.iter().enumerate() {
        counts[2] += vertical[id as usize] as u64;
        for (axis, delta) in [1, v.w].into_iter().enumerate() {
            if axis == 0 && i % v.w == 0 || i < delta {
                continue;
            }
            let other = v.ids[i - delta];
            if id == other {
                continue;
            }
            let pair = (id.min(other), id.max(other));
            let n = cache.get(&pair).copied().unwrap_or_else(|| {
                let n = v.stacks[id as usize]
                    .iter()
                    .zip(&v.stacks[other as usize])
                    .filter(|&(&x, &y)| touches(x, y))
                    .count() as u64;
                if cache.len() < 131072 {
                    cache.insert(pair, n);
                }
                n
            });
            counts[axis] += n;
        }
    }
    let [x, y, z] = v.pitch.map(f64::from);
    counts[0] as f64 * y * z + counts[1] as f64 * x * z + counts[2] as f64 * x * y
}
impl Studio {
    pub(super) fn metrics(&mut self, ui: &mut Ui, v: &Volume) {
        let ws = self.view.as_ref().unwrap();
        ui.collapsing("성능 · 공정별 시간과 메모리", |ui| {
            ui.label(sub(format!(
                "3D {:.1} ms · 캐시 {:.1} MiB",
                ws.last_draw,
                ws.cache_bytes as f64 / 1048576.
            )));
            ui.label(sub("최근 계산 · 각 단계의 압축 구조 크기"));
            ScrollArea::vertical()
                .id_salt("perf")
                .max_height(185.)
                .show_rows(ui, 20., ws.costs.len(), |ui, range| {
                    for i in range {
                        if let Some(c) = &ws.costs[i] {
                            ui.horizontal(|ui| {
                                ui.label(sub(format!(
                                    "{:02}  {:.2} ms   {:.2} MiB {}",
                                    i + 1,
                                    c.ms,
                                    c.bytes as f64 / 1048576.,
                                    if c.partial { "부분" } else { "" }
                                )));
                                if let Some(s) = self.p.steps.get(i) {
                                    ui.add(Label::new(&s.name).truncate());
                                }
                            });
                        }
                    }
                });
        });
        let mut recalc = false;
        ui.horizontal(|ui| {
            recalc |= ui
                .checkbox(&mut self.review.integrated, "통합 자동 검사")
                .changed();
            if ui.small_button("지금 검사").clicked() {
                self.review.integrated = true;
                recalc = true;
            }
        });
        if self.review.integrated {
            if self.review.material == 0 {
                self.review.material = 2;
            }
            ui.horizontal(|ui| {
                ComboBox::from_id_salt("auto-film")
                    .width(74.)
                    .selected_text(v.materials.name(self.review.material))
                    .show_ui(ui, |ui| {
                        for i in (1..v.materials.len())
                            .filter(|&i| v.materials.kind(i) == Kind::Insulator)
                        {
                            recalc |= ui
                                .selectable_value(&mut self.review.material, i, v.materials.name(i))
                                .changed();
                        }
                    });
                ui.label("최소");
                let r = ui.add(
                    DragValue::new(&mut self.review.limit)
                        .range(0.0..=10000.)
                        .suffix(" nm"),
                );
                recalc |= r.drag_stopped() || r.lost_focus() || r.changed() && !r.dragged();
            });
            ui.label(sub("공극 · 개구/PR · 절연막 · 등록한 Open/Short"));
            for s in &ws.notes {
                ui.label(sub(s));
            }
        }
        ui.collapsing("커패시터 · 전극과 유전체 계면적", |ui| {
            let mut pair = self.review.pair.unwrap_or([5, 4]);
            ui.horizontal(|ui| {
                for (k, id) in pair.iter_mut().enumerate() {
                    if *id as usize >= v.materials.len() {
                        *id = [5, 4][k];
                    }
                    ComboBox::from_id_salt(("area", k))
                        .width(72.)
                        .selected_text(v.materials.name(*id as usize))
                        .show_ui(ui, |ui| {
                            for m in 1..v.materials.len() {
                                ui.selectable_value(id, m as u8, v.materials.name(m));
                            }
                        });
                }
                if ui
                    .add_enabled(pair[0] != pair[1], Button::new("계산"))
                    .clicked()
                {
                    recalc = true;
                }
            });
            self.review.pair = Some(pair);
            if let Some((_, area)) = ws.contact.filter(|(p, _)| *p == pair) {
                ui.label(title(format!("{area:.2} nm²")));
            }
            ui.label(sub(
                "두 재료가 맞닿은 모든 면의 합 · 양쪽 전극이 같으면 두 면 모두 포함",
            ));
        });
        if recalc {
            self.run();
        }
    }
}
#[cfg(test)]
#[test]
fn cuboid_contact_counts_bottom_and_side_faces() {
    let mut v = (*Engine::default().run(&example(4), 0).unwrap()).clone();
    v.w = 3;
    v.d = 3;
    v.pitch = [2., 3., 1.];
    v.ids = vec![0; 9];
    v.ids[4] = 1;
    v.stacks = vec![vec![4; 3], vec![4, 5, 5]];
    assert_eq!(contact_area(&v, [5, 4]), 26.);
    assert_eq!(contact_area(&v, [4, 5]), 26.);
}
