// Local-only SEM/TEM registration. Store physical dimensions and registration,
// never raw microscopy or its file path, in the project.
use super::*;
use serde::{Deserialize, Serialize};
use std::fs::File;
#[derive(Clone, Serialize, Deserialize)]
struct Fit {
    axis: usize,
    pos: usize,
    column: usize,
    nm_px: f32,
    shift: [f32; 2],
    angle: f32,
    targets: [f32; 4],
}
fn read_png(path: &std::path::Path) -> Result<ColorImage, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let (w, h) = reader.info().size();
    if w as u64 * h as u64 > 24_000_000 || w > 32768 || h > 32768 {
        return Err("PNG 크기를 2,400만 픽셀 이내로 줄이세요".into());
    }
    let mut data = vec![0; reader.output_buffer_size()];
    let f = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
    let mut image = ColorImage::new([f.width as usize, f.height as usize], Color32::TRANSPARENT);
    let channels = f.color_type.samples();
    for (pixel, src) in image
        .pixels
        .iter_mut()
        .zip(data[..f.buffer_size()].chunks_exact(channels))
    {
        *pixel = match *src {
            [v] => Color32::from_gray(v),
            [v, a] => Color32::from_rgba_unmultiplied(v, v, v, a),
            [r, g, b] => Color32::from_rgb(r, g, b),
            [r, g, b, a] => Color32::from_rgba_unmultiplied(r, g, b, a),
            _ => return Err("지원하지 않는 PNG 형식".into()),
        };
    }
    Ok(image)
}
pub(super) struct Overlay {
    fit: Fit,
    idx: usize,
    section: Option<(Slice, TextureHandle)>,
    photo: Option<TextureHandle>,
    alpha: f32,
    mode: usize,
    marks: Vec<Pos2>,
    length: f32,
    zoom: f32,
    pan: Vec2,
    status: String,
    reference: bool,
}
fn calibrated(s: &Step, fit: &Fit, actual: Option<&crate::inspect::Opening>, u: f32) -> Step {
    let mut step = s.clone();
    for (axis, (k, &n)) in ["topCd", "midCd", "bottomCd"]
        .into_iter()
        .zip(fit.targets.iter())
        .enumerate()
    {
        if n > 0. {
            step.params.insert("profileCd".into(), 1.);
            // Preserve the contribution from the neck, bow and rounded foot.
            let previous = s.param(k, 0.);
            let goal = match actual {
                Some(a) if previous > 0. && s.param("profileCd", 0.) == 1. => {
                    previous + (n - a.cd[axis])
                }
                _ => n,
            };
            step.params.insert(k.into(), goal.clamp(0.001, 10000.));
        }
    }
    let depth = fit.targets[3];
    if depth > 0. {
        let scale = actual.map_or(1., |a| depth / a.depth.max(u));
        if s.op == "multi" {
            step.params.insert(
                "seconds".into(),
                (s.param("seconds", 60.) * scale).clamp(0.01, 36000.),
            );
        } else {
            step.nm = crate::grid::snap(
                if actual.is_some() {
                    s.nm * scale
                } else {
                    depth
                },
                u,
            )
            .clamp(u, 10000.);
        }
    }
    step
}
impl Overlay {
    pub fn new(studio: &Studio, v: &Volume) -> Self {
        let idx = studio.end();
        let axis = if studio.slice.axis == 0 { 0 } else { 1 };
        let pos = if studio.slice.axis == 2 {
            v.d / 2
        } else {
            studio.slice.pos
        };
        let n = [v.d, v.w][axis];
        let column = studio
            .probe
            .map(|p| p[1 - axis])
            .filter(|&x| x < n)
            .unwrap_or_else(|| {
                let mask = crate::engine::pattern(&studio.p, &studio.p.steps[idx]);
                let (mut width, mut best, mut center) = (0, 0, n / 2);
                for x in 0..n {
                    let i = if axis == 1 {
                        pos * v.w + x
                    } else {
                        x * v.w + pos
                    };
                    if mask.get(i) == Some(&true) {
                        width += 1;
                        if width > best {
                            best = width;
                            center = x - width / 2;
                        }
                    } else {
                        width = 0;
                    }
                }
                center
            });
        let fit = studio.p.steps[idx]
            .extra
            .get("nativeFit")
            .and_then(|v| serde_json::from_value::<Fit>(v.clone()).ok())
            .filter(|f| {
                f.axis < 2
                    && (0.001..=10000.).contains(&f.nm_px)
                    && f.targets.iter().all(|x| (0.0..=10000.).contains(x))
                    && f.shift.iter().all(|x| x.abs() <= 100000.)
                    && f.angle.abs() <= 180.
            });
        let reference = fit.is_some();
        Self {
            idx,
            fit: fit.unwrap_or(Fit {
                axis,
                pos,
                column,
                nm_px: 1.,
                shift: [0.; 2],
                angle: 0.,
                targets: [0.; 4],
            }),
            photo: None,
            section: None,
            mode: 0,
            marks: vec![],
            alpha: 0.53,
            length: 100.,
            zoom: 1.,
            pan: Vec2::ZERO,
            status: String::new(),
            reference,
        }
    }
    fn load(&mut self, ctx: &Context, v: &Volume, path: &std::path::Path) -> Result<(), String> {
        let image = read_png(path)?;
        if !self.reference {
            let axis = 1 - self.fit.axis;
            self.fit.nm_px = ([v.w, v.d][axis] as f32 * v.pitch[axis] / image.width() as f32)
                .clamp(0.001, 10000.);
        }
        self.photo = Some(ctx.load_texture("micrograph", image, TextureOptions::LINEAR));
        self.marks.clear();
        self.status = "이미지 로드 완료 · 배율을 확인하세요".into();
        Ok(())
    }
    fn draw(&mut self, ui: &mut Ui, v: &Volume) {
        let s = Slice {
            axis: self.fit.axis,
            pos: self.fit.pos,
            cut: true,
            hidden: 0,
        };
        let (nx, ny) = s.size(v);
        let size = vec2(nx as f32 * v.pitch[1 - s.axis], ny as f32 * v.unit);
        let (r, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(140., 120.)),
            Sense::click_and_drag(),
        );
        if response.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            self.zoom = (self.zoom * (wheel * 0.004).exp()).clamp(0.25, 25.);
        }
        let scale = ((r.size() - vec2(24., 24.)) / size).min_elem() * self.zoom;
        if response.dragged_by(PointerButton::Secondary) {
            self.pan += response.drag_delta();
        }
        if self.mode == 0 && response.dragged_by(PointerButton::Primary) && self.photo.is_some() {
            let d = response.drag_delta() / scale;
            self.fit.shift[0] += d.x;
            self.fit.shift[1] += d.y;
        }
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 9, SOFT);
        let rect = Rect::from_center_size(r.center() + self.pan, size * scale);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        if self.section.as_ref().is_none_or(|(key, _)| *key != s) {
            let res = [nx.clamp(1, 2400), ny.clamp(1, 2400)];
            let im = views::section_image(v, s, res, ny);
            self.section = Some((
                s,
                ui.ctx()
                    .load_texture("registration", im, TextureOptions::NEAREST),
            ));
        }
        p.image(self.section.as_ref().unwrap().1.id(), rect, uv, WHITE);
        let center = rect.center() + Vec2::from(self.fit.shift) * scale;
        let rot = emath::Rot2::from_angle(self.fit.angle.to_radians());
        let pixel = scale * self.fit.nm_px;
        if let Some(tex) = &self.photo {
            let mut mesh = egui::Mesh::with_texture(tex.id());
            mesh.add_rect_with_uv(
                Rect::from_center_size(center, tex.size_vec2() * pixel),
                uv,
                WHITE.gamma_multiply(self.alpha),
            );
            mesh.rotate(rot, center);
            p.add(Shape::mesh(mesh));
        }
        if response.clicked() {
            if let Some(q) = response.interact_pointer_pos() {
                if self.mode == 0 {
                    self.fit.column =
                        (((q.x - rect.left()) / rect.width() * nx as f32) as usize).min(nx - 1);
                } else if self.photo.is_some() {
                    if self.marks.len() == 2 {
                        self.marks.clear();
                    }
                    let offset = rot.inverse() * (q - center) / pixel;
                    if let Some(t) = &self.photo {
                        if !Rect::from_center_size(Pos2::ZERO, t.size_vec2())
                            .contains(offset.to_pos2())
                        {
                            self.status = "이미지 안의 점을 선택하세요".into();
                            return;
                        }
                    }
                    self.marks.push(offset.to_pos2());
                    if self.marks.len() == 2 {
                        let d = self.marks[0].distance(self.marks[1]);
                        if self.mode == 1 && d > 0.001 {
                            self.fit.nm_px = (self.length / d).clamp(0.001, 10000.);
                            self.mode = 0;
                            self.status = "배율 설정 완료 · 치수를 다시 확인하세요".into();
                        } else if self.mode >= 2 {
                            self.fit.targets[self.mode - 2] = (d * self.fit.nm_px).min(10000.);
                        }
                    }
                }
            }
        }
        let x = rect.left() + (self.fit.column as f32 + 0.5) / nx as f32 * rect.width();
        line(
            &p,
            pos2(x, rect.top()),
            pos2(x, rect.bottom()),
            Color32::from_rgb(233, 75, 44),
        );
        let mut first = None;
        for q in &self.marks {
            let pos = center + rot * q.to_vec2() * pixel;
            p.circle(pos, 4., WHITE, Stroke::new(2., BLUE));
            if let Some(a) = first {
                p.line_segment([a, pos], Stroke::new(2., BLUE));
                txt(
                    &p,
                    a.lerp(pos, 0.5) - vec2(0., 10.),
                    Align2::CENTER_BOTTOM,
                    format!("{:.2} nm", a.distance(pos) / scale),
                    14.,
                    true,
                    BLUE,
                );
            }
            first = Some(pos);
        }
        let bar = nice(100. / scale);
        let end = r.right_bottom() - vec2(18., 20.);
        p.line_segment([end - vec2(bar * scale, 0.), end], Stroke::new(2., INK));
        txt(
            &p,
            end - vec2(0., 4.),
            Align2::RIGHT_BOTTOM,
            format!("{bar} nm"),
            11.,
            true,
            INK,
        );
    }
}
impl Studio {
    pub(super) fn cal_dialog(&mut self, ctx: &Context) {
        let Some(mut o) = self.cal.take() else { return };
        let Some(v) = self.view.as_ref().map(|ws| ws.v.clone()) else {
            return;
        };
        if o.idx != self.end() {
            return;
        }
        self.play = None;
        let mut close = false;
        let modal=Modal::new("calibration".into()).show(ctx,|ui|{
            let width=(ctx.screen_rect().width()-68.).clamp(600.,1260.);
            let h=(ctx.screen_rect().height()-165.).clamp(300.,735.);
            ui.set_width(width);
            ui.horizontal(|ui|{
                ui.label(title(format!("실측 단면 대조    ·    {}   {}",o.idx+1,self.p.steps[o.idx].name)));
                if ui.button("SEM / TEM  PNG 열기").clicked(){
                    if let Some(path)=dialog(None,"png"){
                        if let Err(e)=o.load(ctx,&v,&path){o.status=e;}
                    }
                }
                if ui.button("보기 초기화").clicked(){o.pan=Vec2::ZERO;o.zoom=1.;}
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{close=ui.button("닫기").clicked();});
            });
            ui.horizontal(|ui|{
                let f=&mut o.fit;
                ui.selectable_value(&mut f.axis,1,"XZ");
                ui.selectable_value(&mut f.axis,0,"YZ");
                let dims=[v.w,v.d];
                f.pos=f.pos.min(dims[f.axis]-1);f.column=f.column.min(dims[1-f.axis]-1);
                ui.label("절단 위치");
                ui.add(Slider::new(&mut f.pos,0..=dims[f.axis]-1));
                ui.label("측정 열");ui.add(DragValue::new(&mut f.column).range(0..=dims[1-f.axis]-1));
                ui.label(sub("클릭으로 측정 열 선택 · 휠 확대 · 우클릭 드래그로 전체 이동"));
            });
            ui.horizontal_top(|ui|{
                ui.allocate_ui_with_layout(vec2(width-333.,h), Layout::top_down(Align::Min),|ui|o.draw(ui,&v));
                ui.allocate_ui_with_layout(vec2(318.,h),Layout::top_down(Align::Min),|ui|{ui.set_width(318.);
                ScrollArea::vertical().id_salt("fit-controls").max_height(h).show(ui,|ui|{
                    ui.label(title("이미지 정렬"));
                    ui.horizontal(|ui|{
                        ui.label("배율");ui.add(DragValue::new(&mut o.fit.nm_px).range(0.001..=10000.).speed(0.005).suffix(" nm/px"));
                        ui.label("회전");ui.add(DragValue::new(&mut o.fit.angle).range(-180.0..=180.).speed(0.1).suffix("°"));
                    });
                    ui.horizontal(|ui|{
                        for (k,name) in ["X","↓"].iter().enumerate(){
                            ui.label(*name);ui.add(DragValue::new(&mut o.fit.shift[k]).range(-100000.0..=100000.).speed(0.1).suffix(" nm"));
                        }
                    });
                    ui.add(Slider::new(&mut o.alpha,0.0..=1.).text("불투명도"));
                    ui.horizontal(|ui|{
                        ui.label("스케일 바");ui.add(DragValue::new(&mut o.length).range(0.01..=100000.).suffix(" nm"));
                        if ui.selectable_label(o.mode==1,"두 점으로 배율").clicked(){o.mode=1;o.marks.clear();}
                    });
                    if ui.selectable_label(o.mode==0,"이미지 드래그 · 측정 열 선택").clicked(){o.mode=0;o.marks.clear();}
                    ui.label(sub(if o.mode==1{"스케일 바의 양 끝을 클릭하면 배율을 맞춥니다."}else if o.mode==0{"항목 선택 후 두 점 클릭 또는 실측값 입력"}else{"이미지에서 두 점을 찍으면 실측 길이를 기록합니다."}));
                    ui.separator();
                    let actual=crate::inspect::opening_axis(&v,o.fit.column,o.fit.pos,o.fit.axis==0);
                    let measured=actual.as_ref().map(|a|[a.cd[0],a.cd[1],a.cd[2],a.depth]);
                    ui.label(title("개구 치수   ·   nm"));
                    Grid::new("cal-values").min_col_width(45.).striped(true).show(ui,|ui|{
                        for label in ["항목","실측","계산","차이"]{ui.label(sub(label));}ui.end_row();
                        for (k,name) in ["상부 CD","중간 CD","하부 CD","깊이"].iter().enumerate(){
                            if ui.selectable_label(o.mode==k+2,*name).clicked(){o.mode=k+2;o.marks.clear();}
                            let n=&mut o.fit.targets[k];ui.add(DragValue::new(n).speed(0.1).range(0.0..=10000.));
                            if let Some(values)=measured{
                                ui.label(format!("{:.2}",values[k]));
                                if *n>0.{ui.colored_label(BLUE,format!("{:+.2}",values[k]-*n));}else{ui.label("—");}
                            }else{ui.label("—");ui.label("—");}
                            ui.end_row();
                        }
                    });
                    if let Some(a)=&actual{
                        ui.label(sub(format!("계산 측벽각 {:.2}° · 0은 비교에서 제외",a.angle)));
                    }else{ui.label(sub("양쪽 벽 사이의 열린 개구를 클릭하세요."));}
                    let s=&self.p.steps[o.idx];
                    let etch=s.physics()==0 && matches!(s.op.as_str(),"etch"|"hole"|"multi");
                    ui.separator();
                    let save=ui.button("이 단계에 정렬값과 실측값 저장").clicked();
                    let do_fit=ui.add_enabled(etch&&actual.is_some()&&o.fit.targets.iter().any(|&n|n>0.),Button::new("CD · 깊이 보정 적용").fill(PALE)).clicked();
                    ui.label(sub("기존 CD 설정에 실측 차이를 반영하고 깊이 비율로 식각량 또는 시간을 조절합니다. 전체 개구에 적용되며 Ctrl+Z로 취소할 수 있습니다."));
                    if save||do_fit{
                        let mut next=self.p.clone();
                        let mut step=if do_fit{calibrated(s,&o.fit,actual.as_ref(),v.unit)}else{s.clone()};
                        step.extra.insert("nativeFit".into(),serde_json::json!(o.fit));
                        next.steps[o.idx]=step;
                        match next.validate(){Ok(())=>{self.p=next;close=true;},Err(e)=>o.status=e}
                    }
                    ui.label(sub("이미지는 프로젝트에 저장하지 않습니다."));
                    ui.colored_label(BLUE,&o.status);
                });
                });
            });
        });
        if !close && !modal.should_close() {
            self.cal = Some(o);
        }
    }
}

#[test]
fn local_reference_and_profile_fit() {
    let path = std::env::temp_dir().join(format!("nf-reference-{}.png", std::process::id()));
    crate::platform::save_png(&path, 2, 1, &[0x567890, 0xfedcba]).unwrap();
    let image = read_png(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(image.size, [2, 1]);
    assert_eq!(image.pixels[0], Color32::from_rgb(0x56, 0x78, 0x90));
    let mut p: Project =
        serde_json::from_str(include_str!("../examples/DRAM-Cylinder.json")).unwrap();
    let v = Engine::default().run(&p, 24).unwrap();
    let opening = crate::inspect::opening_axis(&v, 100, 48, false).unwrap();
    let fit = Fit {
        axis: 1,
        pos: 48,
        column: 100,
        nm_px: 0.5,
        shift: [-1., 1.],
        angle: 2.,
        targets: [65., 60., 50., opening.depth / 2.],
    };
    let mut result = calibrated(&p.steps[24], &fit, Some(&opening), v.unit);
    assert_eq!(
        result.param("seconds", 0.),
        p.steps[24].param("seconds", 60.) / 2.
    );
    assert_eq!(result.param("bottomCd", 0.), 55.);
    let mut correction = fit.clone();
    correction.targets = [75., 65., 55., 0.];
    p.steps[24] = calibrated(&p.steps[24], &correction, Some(&opening), v.unit);
    let revised = Engine::default().run(&p, 24).unwrap();
    let measured = crate::inspect::opening(&revised, 100, 48).unwrap();
    assert_eq!(measured.cd, [75., 65., 55.]);
    result
        .extra
        .insert("nativeFit".into(), serde_json::json!(fit));
    p.steps[24] = result;
    p.validate().unwrap();
    let data = serde_json::to_string(&p).unwrap();
    assert!(!data.contains("png"));
    let q: Project = serde_json::from_str(&data).unwrap();
    assert_eq!(q.steps[24], p.steps[24]);
}
