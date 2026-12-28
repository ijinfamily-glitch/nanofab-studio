// One record per 4-connected opening on the actual simulation grid.
use super::*;
#[derive(Default)]
pub(super) struct Apertures {
    pub rows: Vec<Row>,
    pub counts: [usize; 3],
    stop: u8,
    target: u8,
}
pub(super) struct Row {
    pub id: usize,
    pub site: [usize; 3],
    pub area: usize,
    pub hit: usize,
    pub depth: [usize; 2],
    center: [f32; 2],
    pub center_reached: bool,
    pub probe: [usize; 2],
}
impl Row {
    fn status(&self) -> usize {
        if self.hit == 0 {
            0
        } else if self.hit < self.area {
            1
        } else {
            2
        }
    }
    fn color(&self) -> Color32 {
        [
            Color32::from_rgb(205, 55, 65),
            Color32::from_rgb(185, 103, 0),
            Color32::from_rgb(1, 128, 104),
        ][self.status()]
    }
    fn percent(&self) -> f64 {
        100. * self.hit as f64 / self.area as f64
    }
}

// A developed window may still contain scum. Recover its intended footprint
// only for an unambiguous coat / single exposure / develop sequence.
fn footprint(p: &Project, idx: usize, old: &Volume, mask: &[bool]) -> Vec<bool> {
    if !mask.is_empty() {
        return mask.to_vec();
    }
    let mut prior = p.steps[..idx].iter().rev().filter(|s| !s.off);
    if let (Some(dev), Some(exp), Some(coat)) = (prior.next(), prior.next(), prior.next()) {
        if dev.op == "develop" && exp.op == "expose" && exp.mask >= 0 && coat.op == "resist" {
            let mut drawn = crate::engine::pattern(p, exp);
            if dev.negative {
                drawn.iter_mut().for_each(|a| *a = !*a);
            }
            return drawn;
        }
    }
    let pr: Vec<_> = old
        .stacks
        .iter()
        .map(|c| matches!(c.last(), Some(9 | 14)))
        .collect();
    if !pr.contains(&true) {
        return vec![];
    }
    old.ids.iter().map(|&id| !pr[id as usize]).collect()
}
impl Apertures {
    pub fn measure(p: &Project, idx: usize, old: &Volume, v: &Volume, mask: &[bool]) -> Self {
        let s = &p.steps[idx];
        let stop = s.param("stopMat", 0.) as u8;
        let mut out = Self {
            stop,
            target: s.mat,
            ..Default::default()
        };
        if s.op == "multi" && stop == 0 {
            return out;
        }
        let mut open = footprint(p, idx, old, mask);
        if open.is_empty() {
            return out;
        }
        let bases: Vec<_> = old
            .stacks
            .iter()
            .map(|c| c.iter().rev().find(|&&m| !matches!(m, 9 | 14)).copied())
            .collect();
        let mut queue = Vec::new();
        for start in 0..open.len() {
            if !open[start] {
                continue;
            }
            queue.clear();
            queue.push(start);
            open[start] = false;
            let (mut sx, mut sy, mut head, mut hit) = (0usize, 0usize, 0, 0);
            let mut depth = [usize::MAX, 0];
            let reached = |i: usize| {
                let before = old.stacks[old.ids[i] as usize].last().copied();
                let after = v.stacks[v.ids[i] as usize].last().copied();
                if stop > 0 {
                    return after == Some(stop);
                }
                // With no stop, only claim clearance of a target actually present.
                let had_target = if matches!(before, Some(9 | 14)) {
                    bases[old.ids[i] as usize] == Some(s.mat)
                } else {
                    before == Some(s.mat)
                };
                had_target && after != Some(s.mat) && !matches!(after, Some(9 | 14))
            };
            while head < queue.len() {
                if head.is_multiple_of(65536) && crate::runtime::check().is_err() {
                    return Self::default();
                }
                let i = queue[head];
                head += 1;
                sx += i % v.w;
                sy += i / v.w;
                hit += usize::from(reached(i));
                let removed = old.stacks[old.ids[i] as usize]
                    .len()
                    .saturating_sub(v.stacks[v.ids[i] as usize].len());
                depth = [depth[0].min(removed), depth[1].max(removed)];
                for j in crate::engine::neighbors(i, v.w, open.len())
                    .into_iter()
                    .flatten()
                {
                    if open[j] {
                        open[j] = false;
                        queue.push(j);
                    }
                }
            }
            let area = queue.len();
            let center = [sx as f32 / area as f32, sy as f32 / area as f32];
            // Prefer a failing cell near the middle, including for nonconvex masks.
            let mut best = f32::INFINITY;
            let mut site = [0; 3];
            let mut probe = [0; 2];
            let mut nearest = f32::INFINITY;
            let mut center_reached = false;
            for &i in &queue {
                let (x, y) = (i % v.w, i / v.w);
                let d = ((x as f32 - center[0]) * v.pitch[0]).powi(2)
                    + ((y as f32 - center[1]) * v.pitch[1]).powi(2);
                if d < nearest {
                    nearest = d;
                    probe = [x, y];
                    center_reached = reached(i);
                } else if d == nearest {
                    // Even widths have two or four equally central voxels.
                    center_reached &= reached(i);
                }
                if hit < area && reached(i) {
                    continue;
                }
                if d < best {
                    best = d;
                    site = [x, y, v.col(x, y).len().saturating_sub(1)];
                }
            }
            let row = Row {
                id: out.rows.len() + 1,
                site,
                area,
                hit,
                depth,
                center,
                probe,
                center_reached,
            };
            out.counts[row.status()] += 1;
            out.rows.push(row);
        }
        out.rows.sort_by_key(Row::status);
        out
    }

    fn status_label(&self, status: usize) -> &'static str {
        if self.stop > 0 {
            ["미도달", "부분", "도달"][status]
        } else {
            ["미제거", "부분", "제거"][status]
        }
    }

    pub fn write(&self, v: &Volume, w: &mut impl std::io::Write) -> std::io::Result<()> {
        writeln!(w,"\u{feff}opening,status,criterion,material_id,X_nm,Y_nm,top_nm,area_nm2,hit_nm2,hit_pct,min_drop_nm,max_drop_nm,cd_top_nm,cd_mid_nm,cd_bottom_nm")?;
        let cell = v.pitch[0] as f64 * v.pitch[1] as f64;
        for row in &self.rows {
            let [x, y, _] = row.site;
            let cd = crate::inspect::opening(v, row.probe[0], row.probe[1])
                .map(|o| o.cd.map(|n| n.to_string()).join(","))
                .unwrap_or_else(|| ",,".into());
            writeln!(
                w,
                "{},{},{},{},{},{},{},{:.2},{:.2},{:.4},{},{},{cd}",
                row.id,
                self.status_label(row.status()),
                if self.stop == 0 {
                    "target_clear"
                } else {
                    "stop_exposed"
                },
                if self.stop == 0 {
                    self.target
                } else {
                    self.stop
                },
                v.coordinate(0, x),
                v.coordinate(1, y),
                v.coordinate(2, v.col(x, y).len()),
                row.area as f64 * cell,
                row.hit as f64 * cell,
                row.percent(),
                v.coordinate(2, row.depth[0]),
                v.coordinate(2, row.depth[1])
            )?;
        }
        w.flush()
    }

    pub fn panel(
        &self,
        ui: &mut Ui,
        v: &Volume,
        selected: Option<[usize; 3]>,
        export: &mut bool,
    ) -> Option<[usize; 3]> {
        if self.rows.is_empty() {
            return None;
        }
        let mut goto = None;
        let issues = self.counts[0] + self.counts[1];
        let title = if self.stop == 0 {
            "대상막 제거"
        } else {
            "정지층 도달"
        };
        let frame = egui::Frame::NONE
            .fill(SOFT)
            .corner_radius(9)
            .inner_margin(8);
        frame.show(ui,|ui|{
            ui.horizontal(|ui|{
                ui.label(RichText::new(format!("개구 {}개 · {title}",self.rows.len())).font(bold(12.)).color(INK))
                    .on_hover_text("XY에서 변을 공유하는 칸을 하나로 묶습니다. 지정한 정지층이 있으면 윗면 노출, 없으면 대상막 제거를 확인합니다.");
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    if ui.small_button("CSV").on_hover_text("개구별 위치·면적·표면 하강량 저장").clicked(){*export=true;}
                });
            });
            ui.horizontal(|ui|{
                for (status,n) in self.counts.iter().copied().enumerate(){
                    let label=self.status_label(status);
                    let color=[Color32::from_rgb(190,44,56),Color32::from_rgb(162,87,0),Color32::from_rgb(0,115,89)][status];
                    ui.label(sub(format!("{label} {n}")).color(if n==0{MUTED}else{color}));
                }
            });
            let row=selected.and_then(|pos|self.rows.iter().find(|r|r.site==pos)).unwrap_or(&self.rows[0]);
            if let Some(o)=crate::inspect::opening(v,row.probe[0],row.probe[1]){
                let [a,b,c]=o.cd;
                ui.label(sub(format!("#{}  X CD 상·중·하  {a} / {b} / {c} nm",row.id))).on_hover_text("개구 중심에 가장 가까운 칸에서 양쪽 벽 사이를 측정합니다.");
            }
            if self.rows.len()<=2048{
                let (r,resp)=ui.allocate_exact_size(vec2(ui.available_width(),92.),Sense::click());
                ui.painter().rect_filled(r,6,WHITE);
                let size=vec2(v.w as f32*v.pitch[0],v.d as f32*v.pitch[1]);
                let frame=Rect::from_center_size(r.center(),size*((r.width()-12.)/size.x).min((r.height()-12.)/size.y));
                ui.painter().rect_stroke(frame,3,Stroke::new(1.,LINE),StrokeKind::Inside);
                let pointer=resp.hover_pos();
                let mut nearest=9.;
                let mut hovered=None;
                let radius=((frame.area()/self.rows.len() as f32).sqrt()*0.18).clamp(1.6,5.);
                for row in &self.rows{
                    let pos=pos2(frame.left()+frame.width()*(row.center[0]+0.5)/v.w as f32,frame.bottom()-frame.height()*(row.center[1]+0.5)/v.d as f32);
                    ui.painter().circle_filled(pos,radius,row.color());
                    if selected==Some(row.site){ui.painter().circle_stroke(pos,radius+2.,Stroke::new(1.5,BLUE));}
                    if let Some(pt)=pointer{
                        let d=pos.distance(pt);
                        if d<nearest{nearest=d;hovered=Some(row);}
                    }
                }
                if let Some(row)=hovered{
                    if resp.clicked(){goto=Some(row.site);}
                    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("#{}  {} · {:.1}%\n클릭하면 단면으로 이동",row.id,self.status_label(row.status()),row.percent()));
                }
            }
            let picked=selected.and_then(|site|self.rows.iter().position(|r|r.site==site));
            ui.horizontal(|ui|{
                if issues>0 && ui.small_button("다음 미완료").on_hover_text("미완료 개구만 순서대로 확인합니다.").clicked(){
                    let next=picked.filter(|&i|i<issues).map_or(0,|i|(i+1)%issues);
                    goto=Some(self.rows[next].site);
                }
                if let Some(i)=picked{
                    let row=&self.rows[i];
                    ui.label(sub(format!("#{}  {:.1}%",row.id,row.percent())).color(row.color()));
                }else if issues==0{ui.label(sub("전체 개구 완료").color(BLUE));}
            });
            ui.collapsing("개구별 결과 · 미완료 우선",|ui|{
                ScrollArea::vertical().id_salt("hole-rows").max_height(130.).show_rows(ui,22.,self.rows.len(),|ui,range|{
                    for i in range{
                        let row=&self.rows[i];
                        let text=format!("#{}   {}   {:.1}%",row.id,self.status_label(row.status()),row.percent());
                        if ui.selectable_label(selected==Some(row.site),sub(text).color(row.color())).on_hover_text(format!("표면 하강 {} – {} nm",v.coordinate(2,row.depth[0]),v.coordinate(2,row.depth[1]))).clicked(){goto=Some(row.site);}
                    }
                });
            });
        });
        goto
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn result(p: &Project) -> (Apertures, Arc<Volume>) {
        let i = p.steps.len() - 1;
        let mut e = Engine::default();
        let before = e.run(p, i - 1).unwrap();
        let v = e.run(p, i).unwrap();
        let mask = crate::engine::pattern(p, &p.steps[i]);
        (Apertures::measure(p, i, &before, &v, &mask), v)
    }
    #[test]
    fn contact_counts_profile_and_csv_match_physical_results() {
        let mut p: Project =
            serde_json::from_str(include_str!("../examples/Contact-CD.json")).unwrap();
        let (a, v) = result(&p);
        assert_eq!(a.counts, [6, 3, 3]);
        assert_eq!(a.rows[6].hit * 2, a.rows[6].area);
        let [x, y, z] = a.rows[6].site;
        assert_eq!(v.at(x, y, z), 2);
        let mut csv = vec![];
        a.write(&v, &mut csv).unwrap();
        let text = String::from_utf8(csv).unwrap();
        assert_eq!(text.lines().count(), 13);
        assert!(text.contains("2025.00,1012.50,50.0000"));
        p.steps[6].params.insert("seconds".into(), 100.);
        assert_eq!(result(&p).0.counts, [0, 0, 12]);
    }
    #[test]
    fn distinguish_missing_seed_from_oxide_clearance() {
        let mut p: Project =
            serde_json::from_str(include_str!("../examples/Cu-Fill.json")).unwrap();
        p.steps.pop();
        assert_eq!(result(&p).0.counts, [3, 0, 12]);
        p.steps[4].params.remove("stopMat");
        assert_eq!(result(&p).0.counts, [0, 0, 15]);
    }
    #[test]
    fn developed_but_blocked_pr_windows_are_still_inspected() {
        let mut p: Project =
            serde_json::from_str(include_str!("../examples/Cu-Fill.json")).unwrap();
        p.steps.truncate(4);
        let mut dev = Step::new("develop", 9, 2.5, -1);
        dev.params.insert("residueNm".into(), 2.5);
        p.steps.extend([
            Step::new("resist", 9, 10., -1),
            Step::new("expose", 9, 2.5, 0),
            dev,
            Step::new("hole", 2, 95., -1),
        ]);
        assert_eq!(result(&p).0.counts, [15, 0, 0]);
        p.steps[6].params.clear();
        assert_eq!(result(&p).0.counts, [0, 0, 15]);
        p.steps[6].negative = true;
        assert_eq!(result(&p).0.counts, [0, 0, 1]);
    }
}
