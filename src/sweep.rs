use super::*;
use std::sync::atomic::Ordering;

pub(super) fn assign(s: &mut Step, key: Option<&str>, v: f32) {
    if let Some(k) = key {
        s.params.insert(k.to_string(), v);
    } else {
        s.nm = v;
    }
}
fn snap(v: f32, step: f32) -> f32 {
    if step == 0.01 {
        (v * 100.).round() / 100.
    } else {
        crate::grid::snap(v, step)
    }
}
struct Candidate {
    model: TextureHandle,
    section: TextureHandle,
    aspect: f32,
    summary: String,
}
type Output = Result<Vec<Candidate>, String>;
pub(super) struct Sweep {
    values: [f32; 3],
    final_step: bool,
    idx: usize,
    cut: Slice,
    step: f32,
    min: f32,
    max: f32,
    key: Option<&'static str>,
    unit: &'static str,
    rx: Option<mpsc::Receiver<Output>>,
    result: Option<Output>,
    ticket: crate::runtime::Ticket,
}
impl Drop for Sweep {
    fn drop(&mut self) {
        self.ticket.fetch_add(1, Ordering::Relaxed);
    }
}
impl Sweep {
    pub fn new(s: &Step, idx: usize, cut: Slice, step: f32) -> Self {
        let (key, value, step, max, unit) = match s.op.as_str() {
            "multi" => (
                Some("seconds"),
                s.param("seconds", 60.),
                0.01,
                36000.,
                " 초",
            ),
            "ald" if s.params.contains_key("cycles") => {
                (Some("cycles"), s.param("cycles", 1.), 1., 100000., " 회")
            }
            "ald" if s.physics() > 0 => (Some("cycles"), (s.nm * 10.).round(), 1., 100000., " 회"),
            _ if s.physics() > 0 && s.op != "spacer" => {
                (Some("timeSec"), s.time_s(), 0.01, 36000., " 초")
            }
            _ => (None, s.nm, step, 10000., " nm"),
        };
        let min = if s.physics() == 0 && matches!(s.op.as_str(), "cmp" | "recess") {
            0.
        } else {
            step
        };
        let min = min.max(s.param("footNm", 0.));
        let delta = snap(value / 4., step).max(step);
        let middle = value.clamp(min + delta, max - delta);
        Self {
            final_step: false,
            idx,
            cut,
            values: [middle - delta, middle, middle + delta].map(|v| snap(v, step)),
            key,
            max,
            unit,
            min,
            step,
            rx: None,
            result: None,
            ticket: Default::default(),
        }
    }
    fn start(&mut self, ctx: Context, mut p: Project, camera: Camera) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.result = None;
        let i = self.idx;
        let values = self.values;
        let end = if self.final_step {
            p.steps.len() - 1
        } else {
            i
        };
        let key = self.key;
        let mut cut = self.cut;
        let ticket = self.ticket.clone();
        let id = ticket.fetch_add(1, Ordering::Relaxed) + 1;
        std::thread::spawn(move || {
            crate::runtime::begin(ticket, id);
            let output = (|| -> Output {
                let mut engine = Engine::default();
                let mut volumes = vec![];
                let mut height = 1;
                for val in values {
                    assign(&mut p.steps[i], key, val);
                    p.validate()?;
                    let estimate = p.estimate();
                    if estimate.risk_16gb
                        || estimate.mib * 1048576. * 3. + crate::runtime::resident() as f64 > 12e9
                    {
                        return Err(
                            "세 조건을 함께 비교하기에는 메모리가 부족합니다. ROI를 줄이세요."
                                .into(),
                        );
                    }
                    let v = engine.run(&p, end)?;
                    height = height.max(v.height());
                    volumes.push(v);
                }
                if cut.axis == 2 {
                    cut.axis = 1;
                    cut.pos = volumes[0].d / 2;
                }
                cut.pos = cut.pos.min(cut.dims(&volumes[0])[cut.axis] - 1);
                volumes
                    .iter()
                    .map(|v| {
                        crate::runtime::check()?;
                        let mesh = Mesh::build(
                            v,
                            Slice {
                                hidden: cut.hidden,
                                ..Default::default()
                            },
                        )?;
                        let (im, _) = render::render(v, &mesh, camera, 510, 330, false);
                        let a = usize::from(cut.axis == 0);
                        let aspect = cut.size(v).0 as f32 * v.pitch[a] / (height as f32 * v.unit);
                        let size = [
                            (580. * aspect).clamp(1., 580.) as usize,
                            (580. / aspect).clamp(1., 580.) as usize,
                        ];
                        let section = views::section_image(v, cut, size, height);
                        let mut summary = format!("높이 {} nm", v.coordinate(2, v.height()));
                        if let Some(n) = v.seal_nm {
                            summary.push_str(&format!(" · 봉합 {n:.1} nm"));
                        }
                        Ok(Candidate {
                            model: ctx.load_texture("model-variant", im, TextureOptions::LINEAR),
                            section: ctx.load_texture(
                                "cut-variant",
                                section,
                                TextureOptions::NEAREST,
                            ),
                            aspect,
                            summary,
                        })
                    })
                    .collect()
            })();
            let _ = tx.send(output);
            ctx.request_repaint();
        });
    }
}
impl Studio {
    pub(super) fn sweep_dialog(&mut self, ctx: &Context) {
        let Some(mut sweep) = self.sweep.take() else {
            return;
        };
        if sweep.idx != self.index {
            return;
        }
        self.play = None;
        if let Some(rx) = &sweep.rx {
            if let Ok(result) = rx.try_recv() {
                sweep.result = Some(result);
                sweep.rx = None;
            }
        }
        let mut close = false;
        let modal = Modal::new("sweep".into()).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 80.).clamp(450., 1030.));
            ui.horizontal(|ui| {
                ui.label(title(format!(
                    "조건 비교   ·   {}",
                    self.p.steps[self.index].name
                )));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("닫기").clicked();
                });
            });
            let mut changed = false;
            ui.horizontal(|ui| {
                changed = ui
                    .add_enabled(
                        sweep.idx + 1 < self.p.steps.len(),
                        Checkbox::new(&mut sweep.final_step, "최종 공정까지 비교"),
                    )
                    .changed();
                ui.label(sub("단면은 같은 축척 · 3D는 같은 시점으로 각각 맞춤"));
            });
            if changed {
                sweep.result = None;
            }
            ui.columns(3, |cols| {
                for (k, ui) in cols.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(title(["A", "B", "C"][k]));
                        if ui
                            .add(
                                DragValue::new(&mut sweep.values[k])
                                    .range(sweep.min..=sweep.max)
                                    .speed(sweep.step.max(0.1))
                                    .suffix(sweep.unit),
                            )
                            .changed()
                        {
                            sweep.values[k] = snap(sweep.values[k], sweep.step);
                            changed = true;
                        }
                    });
                    let w = ui.available_width();
                    let h = (ctx.screen_rect().height() * 0.26).min(w * 0.65);
                    if let Some(Ok(list)) = &sweep.result {
                        let c = &list[k];
                        for (tex, aspect) in [(&c.model, 510. / 330.), (&c.section, c.aspect)] {
                            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                            let size = vec2(aspect, 1.) * (w / aspect).min(h);
                            ui.painter().rect_filled(r, 8, SOFT);
                            ui.painter().image(
                                tex.id(),
                                Rect::from_center_size(r.center(), size),
                                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                WHITE,
                            );
                        }
                        ui.label(sub(&c.summary));
                        if button(ui, "이 조건 적용", true).clicked() && !changed {
                            assign(&mut self.p.steps[self.index], sweep.key, sweep.values[k]);
                            close = true;
                        }
                    } else {
                        ui.allocate_space(vec2(w, h * 2.));
                    }
                }
            });
            if changed {
                sweep.result = None;
                sweep.rx = None;
                sweep.ticket.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(Err(e)) = &sweep.result {
                ui.colored_label(Color32::DARK_RED, e);
            }
            if sweep.rx.is_some() {
                ui.label(sub("세 조건 계산 중…"));
            } else if (sweep.result.is_none() && !ui.input(|i| i.pointer.primary_down()))
                || ui.button("다시 계산").clicked()
            {
                sweep.start(ctx.clone(), self.p.clone(), self.cam);
            }
        });
        if !close && !modal.should_close() {
            self.sweep = Some(sweep);
        }
    }
}
