// A drag proposes one recipe edit. Never paint directly into simulation data.
use super::*;
use crate::runtime;
use std::sync::atomic::Ordering;
#[derive(Clone, Copy)]
struct Handle {
    at: [usize; 3],
    edge: usize,
    mat: u8,
    surface: bool,
    start: f32,
    scale: f32,
}
impl Handle {
    fn target(self, y: f32) -> usize {
        (self.edge as f32 + (self.start - y) / self.scale)
            .round()
            .max(0.) as usize
    }
    fn height(self, v: &Volume) -> Option<usize> {
        let c = v.col(self.at[0], self.at[1]);
        if self.surface {
            return Some(c.len());
        }
        (0..c.len())
            .filter(|&k| c[k] == self.mat && c.get(k + 1) != Some(&self.mat))
            .map(|k| k + 1)
            .min_by_key(|k| k.abs_diff(self.edge))
    }
}
struct Offer {
    step: usize,
    old: f32,
    new: f32,
    unit: &'static str,
    actual: usize,
}
fn search(p: &mut Project, end: usize, h: Handle, target: usize) -> Result<Offer, String> {
    let [x, y, _] = h.at;
    let mut k = Volume::last_change(p, end, [x, y, h.edge - 1])?;
    if let Ok(i) = Volume::last_change(p, end, [x, y, h.edge]) {
        if matches!(
            p.steps[i].op.as_str(),
            "etch" | "hole" | "wet" | "multi" | "cmp" | "recess"
        ) {
            k = k.max(i);
        }
    }
    let s = &p.steps[k];
    let remove = matches!(
        s.op.as_str(),
        "etch" | "hole" | "wet" | "multi" | "recess" | "cmp"
    );
    if !remove
        && !matches!(
            s.op.as_str(),
            "deposit"
                | "ald"
                | "cvd"
                | "pvd"
                | "fill"
                | "epi"
                | "coat"
                | "metal"
                | "oxide"
                | "resist"
                | "selective"
        )
    {
        return Err(format!(
            "{}단계 · {} 경계는 직접 조절할 수 없습니다",
            k + 1,
            s.name
        ));
    }
    let reverse =
        remove && !(s.recess_target() || (s.op == "cmp" && s.physics() == 0 && !s.cmp_removal()));
    let unit = p.die.axes()[2];
    let c = design::Control::get(s, unit);
    let sign = if (target > h.edge) ^ reverse { 1. } else { -1. };
    let mut jump = (target.abs_diff(h.edge) as f32
        * unit
        * if c.unit == "nm" {
            1.
        } else {
            c.value / s.nominal().max(unit)
        })
    .max(c.step);
    let mut e = Engine::default();
    let mut best = Offer {
        step: k,
        old: c.value,
        new: c.value,
        unit: c.unit,
        actual: h.edge,
    };
    let mut low = 0.;
    let mut high = None;
    for _ in 0..10 {
        runtime::check()?;
        let v = (c.value + sign * jump).clamp(c.step, c.max);
        c.set(&mut p.steps[k], v);
        let val = design::Control::get(&p.steps[k], unit).value;
        let out = e.run(p, end)?;
        let got = h.height(&out);
        if let Some(z) = got {
            if z.abs_diff(target) < best.actual.abs_diff(target) {
                best.new = val;
                best.actual = z;
                if z == target {
                    break;
                }
            }
        }
        if got.is_none_or(|z| (z > target) == (target > h.edge)) {
            high = Some(jump);
        } else {
            low = jump;
            if high.is_none() && (v == c.step || v == c.max) {
                break;
            }
        }
        if let Some(hi) = high {
            if hi - low < c.step {
                break;
            }
            jump = (hi + low) * 0.5;
        } else {
            jump *= 2.;
        }
    }
    if best.new == best.old {
        return Err(
            "더 가까운 조건이 없습니다. 정지층, 선택한 경계와 격자 간격을 확인하세요.".into(),
        );
    }
    Ok(best)
}
type Answer = Result<Offer, String>;
struct Request {
    ticket: runtime::Ticket,
    rx: mpsc::Receiver<Answer>,
    answer: Option<Answer>,
    target: usize,
    original: Project,
    end: usize,
}
impl Drop for Request {
    fn drop(&mut self) {
        self.ticket.fetch_add(1, Ordering::Relaxed);
    }
}
#[derive(Default)]
pub(super) struct Direct {
    handle: Option<Handle>,
    owner: Option<Id>,
    request: Option<Request>,
}
impl Direct {
    pub fn busy(&self) -> bool {
        self.request.is_some()
    }
    pub fn dragging(&self, ui: &Ui) -> bool {
        self.handle.is_some() || ui.input(|i| i.modifiers.command)
    }
}
impl Studio {
    pub(super) fn edit_boundary(
        &mut self,
        ui: &Ui,
        resp: &Response,
        v: &Volume,
        scale: f32,
        pick: impl FnOnce(Pos2) -> Option<[usize; 3]>,
    ) {
        if resp.drag_started_by(PointerButton::Primary)
            && !self.pending
            && ui.input(|i| i.modifiers.command)
            && !self.direct.busy()
        {
            let Some(point) = ui.input(|i| i.pointer.press_origin()) else {
                return;
            };
            if scale < 0.01 {
                return;
            }
            if let Some([x, y, z]) = pick(point).filter(|q| q[0] < v.w && q[1] < v.d) {
                let c = v.col(x, y);
                let mut edge = z.saturating_add(1).min(c.len());
                while edge > 0 && c[edge - 1] == 0 {
                    edge -= 1;
                }
                if edge == 0 {
                    return;
                }
                let mat = c[edge - 1];
                while c.get(edge) == Some(&mat) {
                    edge += 1
                }
                self.direct.owner = Some(resp.id);
                self.direct.handle = Some(Handle {
                    surface: edge == c.len(),
                    at: [x, y, z],
                    edge,
                    mat,
                    start: point.y,
                    scale,
                });
                self.play = None;
            }
        }
        if self.direct.owner != Some(resp.id) {
            return;
        }
        let Some(h) = self.direct.handle else { return };
        if ui.input(|i| i.key_pressed(Key::Escape) || !i.focused) {
            self.direct.handle = None;
            return;
        }
        let Some(pt) = ui.input(|i| i.pointer.latest_pos()) else {
            self.direct.handle = None;
            return;
        };
        let target = h.target(pt.y).min(self.p.die.z_limit());
        let center = resp.rect.shrink2(vec2(96., 23.)).clamp(pt + vec2(0., -28.));
        ui.painter()
            .rect_filled(Rect::from_center_size(center, vec2(190., 32.)), 7, INK);
        txt(
            ui.painter(),
            center,
            Align2::CENTER_CENTER,
            format!(
                "Z {} → {} nm",
                v.coordinate(2, h.edge),
                v.coordinate(2, target)
            ),
            13.,
            true,
            WHITE,
        );
        if ui.input(|i| !i.pointer.primary_down()) {
            self.direct.handle = None;
            if target == h.edge || !resp.drag_stopped() {
                return;
            }
            let (tx, rx) = mpsc::channel();
            let ticket = runtime::Ticket::default();
            let signal = ticket.clone();
            let mut p = self.p.clone();
            let end = self.end();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                runtime::begin(signal, 0);
                let _ = tx.send(search(&mut p, end, h, target));
                ctx.request_repaint();
            });
            self.direct.request = Some(Request {
                ticket,
                rx,
                answer: None,
                target,
                original: self.p.clone(),
                end,
            });
        }
    }
    pub(super) fn direct_dialog(&mut self, ctx: &Context) {
        let Some(mut req) = self.direct.request.take() else {
            return;
        };
        if req.answer.is_none() {
            match req.rx.try_recv() {
                Ok(a) => req.answer = Some(a),
                Err(mpsc::TryRecvError::Disconnected) => req.answer = Some(Err("계산 중단".into())),
                _ => ctx.request_repaint_after(Duration::from_millis(150)),
            }
        }
        let mut done = false;
        let modal = Modal::new("boundary".into()).show(ctx, |ui| {
            ui.set_width(390.);
            ui.label(title("경계 이동 · 공정 조건 탐색"));
            let z = self.p.die.axes()[2];
            ui.label(sub(format!(
                "{}단계 기준 · 목표 높이 {} nm",
                req.end + 1,
                z * req.target as f32
            )));
            match &req.answer {
                None => {
                    ui.spinner();
                    ui.label("해당 위치의 공정을 찾아 후속 구조를 계산 중입니다.");
                }
                Some(Err(e)) => {
                    ui.label(e);
                }
                Some(Ok(_)) if req.original != self.p => {
                    ui.label("설계가 변경되었습니다. 다시 선택하세요.");
                }
                Some(Ok(a)) => {
                    let s = &mut self.p.steps[a.step];
                    ui.label(format!(
                        "{}단계 {}   ·   {} → {} {}",
                        a.step + 1,
                        s.name,
                        a.old,
                        a.new,
                        a.unit
                    ));
                    ui.label(format!(
                        "계산된 높이 {} nm  ·  오차 {:.2} nm",
                        z * a.actual as f32,
                        z * a.actual.abs_diff(req.target) as f32
                    ));
                    ui.label(sub("같은 공정이 적용되는 다른 위치도 함께 바뀝니다."));
                    if button(ui, "조건 적용", true).clicked() {
                        design::Control::get(s, z).set(s, a.new);
                        self.sequence.moved = true;
                        done = true;
                    }
                }
            }
            if ui.button("취소").clicked() {
                done = true;
            }
        });
        if !done && !modal.should_close() {
            self.direct.request = Some(req);
        }
    }
}
#[test]
fn drag_exposed_film_and_etch_floor() {
    let mut p = example(0);
    p.steps.truncate(1);
    p.steps.push(Step::new("deposit", 2, 20., -1));
    let h = Handle {
        at: [5, 5, 30],
        mat: 2,
        surface: true,
        edge: 34,
        start: 0.,
        scale: 1.,
    };
    assert_eq!(search(&mut p, 1, h, 36).unwrap().new, 25.);
    p.steps.push(Step::new("etch", 2, 10., -1));
    let a = search(&mut p, 2, Handle { edge: 32, ..h }, 30).unwrap();
    assert_eq!((a.step, a.new, a.actual), (2, 15., 30));
}

#[test]
fn integrated_edit_tracks_real_hole_floor() {
    let mut p: Project =
        serde_json::from_str(include_str!("../examples/Integration-Edit.json")).unwrap();
    let v = Engine::default().run(&p, 4).unwrap();
    let edge = v.col(35, 55).len();
    assert_eq!(edge, 46);
    let h = Handle {
        at: [35, 55, edge - 1],
        mat: 2,
        surface: true,
        edge,
        start: 0.,
        scale: 1.,
    };
    let a = search(&mut p, 4, h, 38).unwrap();
    assert_eq!((a.step, a.new, a.actual), (3, 44., 38));
}
