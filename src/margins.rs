use super::*;
use crate::{audit, metrology};
use std::sync::atomic::Ordering;
#[derive(Clone, PartialEq)]
struct Plan {
    step: usize,
    offset: f32,
    cd: f32,
    wide: bool,
    ids: [u8; 4],
    landing: f32,
    plane: bool,
    gap: f32,
    shared: bool,
    check_pair: bool,
}
#[derive(Clone)]
struct Row {
    delta: [f32; 3],
    area: f64,
    percent: f32,
    space: f32,
    film: f32,
    label: String,
    site: Option<[usize; 3]>,
}
impl Row {
    fn ok(&self) -> bool {
        self.label.is_empty()
    }
}
impl Plan {
    fn count(&self) -> usize {
        if self.wide {
            5
        } else {
            3
        }
    }
    fn cases(&self) -> Vec<[f32; 3]> {
        let r = self.count() as i32 / 2;
        let mut a = vec![];
        for c in if self.cd == 0. {
            vec![0.]
        } else {
            vec![-self.cd, 0., self.cd]
        } {
            for y in (-r..=r).rev() {
                for x in -r..=r {
                    a.push([x as f32 * self.offset, y as f32 * self.offset, c]);
                }
            }
        }
        a
    }
    fn shift(&self, p: &mut Project, delta: [f32; 3]) {
        let mask = p.steps[self.step].mask;
        for (i, s) in p.steps.iter_mut().enumerate() {
            if i != self.step && (!self.shared || s.mask != mask) {
                continue;
            }
            if s.physics() == 0 && s.param("profileCd", 0.) == 1. && delta[2] != 0. {
                for key in ["topCd", "midCd", "bottomCd"] {
                    if let Some(n) = s.params.get_mut(key) {
                        if *n > 0. {
                            *n = (*n + delta[2]).max(0.001);
                        }
                    }
                }
            }
            for (k, v) in ["dx", "dy", "bias"].into_iter().zip(delta) {
                if v != 0. {
                    s.params.insert(k.into(), s.param(k, 0.) + v);
                }
            }
        }
    }
    fn evaluate(&self, v: &Volume, delta: [f32; 3], nets: &[audit::Net]) -> Result<Row, String> {
        let [a, pad, b, film] = self.ids;
        if a == pad {
            return Err("접속부와 랜딩 재료를 구분하세요".into());
        }
        let mut landed = 0;
        let mut footprint = 0;
        let mut site = None;
        // The uppermost pad plane is a useful denominator for tapered vias.
        // Full projection is available for multi-level/multi-pad geometries.
        let pad_tops: Vec<_> = v
            .stacks
            .iter()
            .map(|s| s.iter().rposition(|&m| m == pad))
            .collect();
        let z_pad = v.ids.iter().filter_map(|&id| pad_tops[id as usize]).max();
        let data: Vec<_> = v
            .stacks
            .iter()
            .map(|c| {
                if self.plane {
                    let z = z_pad? + 1;
                    (c.get(z) == Some(&a)).then(|| (z, c[z - 1] == pad))
                } else {
                    c.iter()
                        .position(|&m| m == a)
                        .map(|z| (z, z > 0 && c[z - 1] == pad))
                }
            })
            .collect();
        for (i, &id) in v.ids.iter().enumerate() {
            if let Some((z, hit)) = data[id as usize] {
                footprint += 1;
                if hit {
                    landed += 1;
                } else {
                    site.get_or_insert([i % v.w, i / v.w, z]);
                }
            }
        }
        let percent = landed as f32 * 100. / footprint.max(1) as f32;
        let mut fails = vec![];
        if landed == 0 {
            fails.push("Open".to_string());
        } else if percent < self.landing {
            fails.push("Landing 부족".into());
        }
        let mut space = f32::INFINITY;
        let mut thickness = f32::INFINITY;
        if self.check_pair && data.iter().any(Option::is_some) {
            let g = metrology::isolation(v, [a, b], film)?;
            space = g.distance;
            thickness = g.film;
            if g.distance == 0. {
                let contact = metrology::area(v, [a, b]).raw;
                fails.push(
                    if contact > 0. {
                        "Short 의심"
                    } else {
                        "모서리 접촉"
                    }
                    .into(),
                );
                site = Some(g.closest);
            } else if g.missing || !g.film.is_finite() {
                fails.push("막 누락·미검출".into());
                site = Some(g.xyz);
            } else if g.distance.min(g.film) < self.gap {
                fails.push("간격 미달".into());
                site = Some(g.closest);
            }
        }
        for finding in audit::wiring(v, nets).into_iter().filter(|r| r.bad) {
            fails.push(finding.label);
            site = Some(finding.xyz);
        }
        Ok(Row {
            delta,
            percent,
            area: landed as f64 * v.pitch[0] as f64 * v.pitch[1] as f64,
            space,
            film: thickness,
            label: fails.join(" · "),
            site,
        })
    }
}
pub(super) struct Margins {
    plan: Plan,
    rows: Vec<Row>,
    selected: usize,
    error: String,
    rx: Option<mpsc::Receiver<Result<Row, String>>>,
    ticket: crate::runtime::Ticket,
}
impl Drop for Margins {
    fn drop(&mut self) {
        self.ticket.fetch_add(1, Ordering::Relaxed);
    }
}
fn value(n: f32) -> String {
    if n.is_finite() {
        format!("{n:.2}")
    } else {
        "".into()
    }
}
impl Margins {
    pub fn new(p: &Project, current: usize) -> Self {
        let step = if p.steps[current].mask >= 0 && !p.steps[current].off {
            current
        } else {
            p.steps
                .iter()
                .position(|s| {
                    !s.off
                        && s.mask >= 0
                        && (s.param("profileCd", 0.) == 1.
                            || s.physics() > 0 && matches!(s.op.as_str(), "multi" | "etch"))
                })
                .or_else(|| {
                    p.steps.iter().rposition(|s| {
                        !s.off
                            && s.mask >= 0
                            && matches!(s.op.as_str(), "etch" | "multi" | "expose")
                    })
                })
                .or_else(|| p.steps.iter().rposition(|s| s.mask >= 0))
                .unwrap_or(0)
        };
        let storage = p.extra.contains_key("nativeIsolation") || p.name.contains("DRAM");
        Self {
            plan: Plan {
                step,
                offset: p.die.unit * if storage { 5. } else { 2. },
                cd: p.die.unit * 2.,
                wide: false,
                ids: if storage { [5, 8, 7, 4] } else { [8, 18, 7, 2] },
                landing: 90.,
                plane: true,
                gap: p.die.unit,
                shared: false,
                check_pair: storage,
            },
            rows: vec![],
            selected: 0,
            error: String::new(),
            rx: None,
            ticket: Default::default(),
        }
    }
    fn launch(&mut self, ctx: Context, p: Project, nets: Vec<audit::Net>) {
        self.error.clear();
        self.rows.clear();
        self.selected = self.plan.cases().len() / 2;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ticket = self.ticket.clone();
        let id = ticket.fetch_add(1, Ordering::Relaxed) + 1;
        let plan = self.plan.clone();
        std::thread::spawn(move || {
            crate::runtime::begin(ticket, id);
            let mut engine = Engine::default();
            for d in plan.cases() {
                let mut q = p.clone();
                plan.shift(&mut q, d);
                let result = (|| {
                    crate::runtime::check()?;
                    q.validate()?;
                    if q.estimate().risk_16gb {
                        return Err("ROI를 줄여서 분석하세요".into());
                    }
                    let v = engine.run(&q, q.steps.len() - 1)?;
                    plan.evaluate(&v, d, &nets)
                })();
                let failed = result.is_err();
                if tx.send(result).is_err() {
                    return;
                }
                ctx.request_repaint();
                if failed {
                    return;
                }
            }
            drop(tx);
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(Ok(row)) => self.rows.push(row),
                    Ok(Err(e)) => {
                        self.error = e;
                        self.rx = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.rx = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }
    }
    fn csv(&self) -> String {
        let mut out=String::from("\u{feff}step,dx_nm,dy_nm,cd_delta_nm,landing_nm2,landing_pct,spacing_nm,film_nm,result,x_cell,y_cell,z_cell\n");
        for r in &self.rows {
            let [x, y, cd] = r.delta;
            let pos = r
                .site
                .map(|p| p.map(|n| n.to_string()).join(","))
                .unwrap_or_else(|| ",,".into());
            out += &format!(
                "{},{x},{y},{cd},{:.3},{:.3},{},{},{},{}\n",
                self.plan.step + 1,
                r.area,
                r.percent,
                value(r.space),
                value(r.film),
                if r.ok() {
                    "OK".to_owned()
                } else {
                    format!("\"{}\"", r.label.replace('"', "\"\""))
                },
                pos
            );
        }
        out
    }
    fn controls(&mut self, ui: &mut Ui, p: &Project) {
        let old = self.plan.clone();
        let plan = &mut self.plan;
        ui.horizontal_wrapped(|ui| {
            ui.label("변경 단계");
            ComboBox::from_id_salt("margin-step")
                .width(183.)
                .selected_text(format!("{}  {}", plan.step + 1, p.steps[plan.step].name))
                .show_ui(ui, |ui| {
                    for (i, s) in p
                        .steps
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.mask >= 0 && !s.off)
                    {
                        ui.selectable_value(&mut plan.step, i, format!("{}  {}", i + 1, s.name));
                    }
                });
            ui.checkbox(&mut plan.shared, "같은 마스크 전체");
            ui.label("XY 간격");
            ui.add(
                DragValue::new(&mut plan.offset)
                    .range(0.1..=500.)
                    .speed(0.1)
                    .suffix(" nm"),
            );
            ui.label("CD ±").on_hover_text(
                "마스크 바이어스와 직접 입력한 상·중·하 CD에 같은 증분을 적용합니다.",
            );
            ui.add(
                DragValue::new(&mut plan.cd)
                    .range(0.0..=500.)
                    .speed(0.1)
                    .suffix(" nm"),
            );
            ui.checkbox(&mut plan.wide, "5 × 5");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("접속부");
            metrics::choose(ui, &p.materials, "land-a", &mut plan.ids[0], 77.);
            ui.label("아래 받침");
            metrics::choose(ui, &p.materials, "land-b", &mut plan.ids[1], 77.);
            ui.checkbox(&mut plan.plane, "받침면").on_hover_text(
                "가장 높은 받침 바로 위의 접속부 면적 기준 · 끄면 전체 XY 투영 기준",
            );
            ui.label("최소 랜딩");
            ui.add(
                DragValue::new(&mut plan.landing)
                    .range(0.0..=100.)
                    .suffix("%"),
            );
            ui.checkbox(&mut plan.check_pair, "절연 검사");
            if plan.check_pair {
                ui.label("상대 전극");
                metrics::choose(ui, &p.materials, "land-c", &mut plan.ids[2], 68.);
                ui.label("절연막");
                metrics::choose(ui, &p.materials, "land-d", &mut plan.ids[3], 68.);
                ui.add(
                    DragValue::new(&mut plan.gap)
                        .range(0.0..=10000.)
                        .speed(0.1)
                        .suffix(" nm"),
                );
            }
        });
        if *plan != old {
            self.rows.clear();
            self.error.clear();
        }
    }
}
impl Studio {
    pub(super) fn margin_dialog(&mut self, ctx: &Context) {
        let Some(mut m) = self.margins.take() else {
            return;
        };
        self.play = None;
        m.poll();
        let mut close = false;
        let mut apply = None;
        let modal=Modal::new("margins".into()).show(ctx,|ui|{
            ui.set_width((ctx.screen_rect().width()-70.).clamp(500.,1080.));
            ui.horizontal(|ui|{
                ui.label(title("공정 마진   ·   Overlay × CD"));
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{close=ui.button("닫기").clicked();});
            });
            ui.label(sub(format!("현재 조건 대비 증분 · 최종 단계까지 재계산 · 배선 규칙 {}개 · 랜딩은 선택한 접속부 면적 중 받침과 수직 접촉한 비율",self.review.nets.len())));
            ui.add_enabled_ui(m.rx.is_none(),|ui|m.controls(ui,&self.p));
            let count=m.plan.cases().len();
            ui.horizontal(|ui|{
                if m.rx.is_some(){
                    if ui.button("중단").clicked(){m.ticket.fetch_add(1,Ordering::Relaxed);m.rx=None;m.error="중단됨 · 일부 결과".into();}
                    ui.add(ProgressBar::new(m.rows.len()as f32/count as f32).desired_width(250.).show_percentage());
                }else if ui.add_enabled(self.p.steps[m.plan.step].mask>=0&&!self.p.steps[m.plan.step].off,Button::new(format!("{count}개 조건 계산")).fill(PALE)).clicked(){
                    m.launch(ctx.clone(),self.p.clone(),self.review.nets.clone());
                }
                if !m.rows.is_empty(){
                    ui.label(format!("충족 {} / {}개",m.rows.iter().filter(|r|r.ok()).count(),m.rows.len()));
                    if ui.button("CSV 저장").clicked(){
                        if let Some(path)=dialog(Some("process-window.csv"),"csv"){
                            if let Err(e)=std::fs::write(path,m.csv()){m.error=e.to_string();}
                        }
                    }
                }
                if !m.error.is_empty(){ui.colored_label(Color32::DARK_RED,&m.error);}
            });
            let n=m.plan.count();let cases=m.plan.cases();
            let groups=count/(n*n);
            let cell=((ui.available_width()/groups as f32-37.)/n as f32).min(107.);
            let height=((ctx.screen_rect().height()-336.)/n as f32).clamp(27.,57.);
            ui.horizontal_top(|ui|{
                for (page,page_cases) in cases.chunks(n*n).enumerate(){
                    ui.vertical(|ui|{
                        ui.set_width(cell*n as f32+27.);
                        ui.label(title(format!("CD {:+} nm",page_cases[0][2])));
                        let (rect,_)=ui.allocate_exact_size(vec2(cell*n as f32+27.,height*n as f32+24.),Sense::hover());
                        for (k,&[x,y,_]) in page_cases.iter().enumerate(){
                            let i=page*n*n+k;
                            let r=Rect::from_min_size(rect.min+vec2(27.+(k%n)as f32*cell,(k/n)as f32*height),vec2(cell,height)).shrink(1.5);
                            let painter=ui.painter();
                            if k%n==0{txt(painter,r.left_center()-vec2(3.,0.),Align2::RIGHT_CENTER,format!("{y:+}"),10.,false,MUTED);}
                            if k/n==n-1{txt(painter,r.center_bottom()+vec2(0.,4.),Align2::CENTER_TOP,format!("{x:+}"),10.,false,MUTED);}
                            if let Some(row)=m.rows.get(i){
                                let (fill,ink)=if row.ok(){(Color32::from_rgb(218,247,234),Color32::from_rgb(0,101,74))}else{(Color32::from_rgb(255,229,224),Color32::from_rgb(171,42,27))};
                                painter.rect_filled(r,6,fill);
                                txt(painter,r.center(),Align2::CENTER_CENTER,format!("{:.0}%",row.percent),12.,true,ink);
                                if m.selected==i{painter.rect_stroke(r,6,Stroke::new(2.,BLUE),StrokeKind::Inside);}
                                if ui.interact(r,ui.id().with(i),Sense::click()).on_hover_text(format!("X {x:+} · Y {y:+} nm   {}",row.label)).clicked(){m.selected=i;}
                            }else{painter.rect_filled(r,6,SOFT);}
                        }
                    });
                }
            });
            ui.label(sub("가로 X · 세로 Y (nm)   /   셀 값은 랜딩 비율   /   초록은 지정 조건 충족, 빨강은 확인 필요"));
            if let Some(row)=m.rows.get(m.selected){
                ui.horizontal_wrapped(|ui|{
                    let [x,y,cd]=row.delta;
                    ui.label(title(format!("X {x:+}   Y {y:+}   CD {cd:+} nm")));
                    ui.label(format!("랜딩 {:.2} nm² · {:.1}%",row.area,row.percent));
                    if row.space.is_finite(){ui.label(format!("최단 간격 {:.2} nm",row.space));}
                    if row.film.is_finite(){ui.label(format!("축 방향 막 {:.2} nm",row.film));}
                    ui.colored_label(if row.ok(){BLUE}else{Color32::DARK_RED},if row.ok(){"조건 충족"}else{&row.label});
                });
                if ui.add_enabled(m.rx.is_none(),Button::new("선택 조건 적용 · 최종 단면 보기").fill(PALE)).clicked(){apply=Some(row.clone());}
            }
        });
        if let Some(r) = apply {
            m.plan.shift(&mut self.p, r.delta);
            self.sequence.mode = 1;
            self.index = m.plan.step;
            if let Some(xyz) = r.site.filter(|_| !r.ok()) {
                self.probe = Some(xyz);
                self.slice.axis = 1;
                self.slice.pos = xyz[1];
                self.mode = 0;
                self.set_line(None);
            }
            self.scroll_to = true;
            self.tab = 0;
        } else if !close && !modal.should_close() {
            self.margins = Some(m);
        }
    }
}

#[test]
fn sweep_keeps_nominal_and_shifts_calibrated_cd() {
    let p: Project = serde_json::from_str(include_str!("../examples/DRAM-Cylinder.json")).unwrap();
    let mut plan = Margins::new(&p, 34).plan.clone();
    assert_eq!(plan.step, 24);
    assert_eq!(plan.cases().len(), 27);
    assert_eq!(plan.cases()[13], [0.; 3]);
    let mut e = Engine::default();
    for i in [13, 0] {
        let mut q = p.clone();
        let delta = plan.cases()[i];
        plan.shift(&mut q, delta);
        if i == 13 {
            assert_eq!(p, q);
        }
        assert_eq!(
            q.steps[24].param("topCd", 0.),
            p.steps[24].param("topCd", 0.) + delta[2]
        );
        q.validate().unwrap();
        let v = e.run(&q, 34).unwrap();
        let r = plan.evaluate(&v, delta, &[]).unwrap();
        println!("case {i}: {} {} {} {}", r.percent, r.space, r.film, r.label);
        if i == 13 {
            assert!(r.ok());
            assert_eq!(r.percent, 100.);
        } else {
            assert!(r.percent < 100.);
        }
    }
    plan.wide = true;
    assert_eq!(plan.cases().len(), 75);
}
