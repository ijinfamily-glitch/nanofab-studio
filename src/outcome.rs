// Measurements use the two actual simulation snapshots, including mask offsets.
use super::*;
#[derive(Default)]
pub(super) struct Outcome {
    pub text: String,
    pub apertures: apertures::Apertures,
    pub site: Option<[usize; 3]>,
    pub openings: Vec<(usize, usize)>,
}
impl Outcome {
    pub fn measure(p: &Project, idx: usize, old: &Volume, v: &Volume) -> Self {
        let s = &p.steps[idx];
        let mut out = Self::default();
        if s.off || v.ids.len() > 1_048_576 {
            return out;
        }
        let area = v.pitch[0] as f64 * v.pitch[1] as f64;
        let volume = |voxels: u64| voxels as f64 * area * v.unit as f64;
        let xyz = |i: usize, z: usize| [i % v.w, i / v.w, z];
        let stop = s.param("stopMat", 0.) as u8;
        match s.op.as_str() {
            "resist" | "ash" | "expose" => {
                let mut lo = usize::MAX;
                let mut hi = 0;
                let mut thin = 0;
                let mut count = 0;
                let threshold = s.param("minPrNm", 0.);
                let active = crate::engine::pattern_at(p, s, old);
                let lengths: Vec<_> = v
                    .stacks
                    .iter()
                    .map(|c| {
                        c.iter()
                            .rev()
                            .take_while(|&&m| {
                                if s.op == "expose" {
                                    m == 14
                                } else {
                                    matches!(m, 9 | 14)
                                }
                            })
                            .count()
                    })
                    .collect();
                for (i, &id) in v.ids.iter().enumerate() {
                    if !active.is_empty() && !active[i] {
                        continue;
                    }
                    let n = lengths[id as usize];
                    if n > 0 {
                        count += 1;
                        lo = lo.min(n);
                        hi = hi.max(n);
                        if s.op == "ash" || v.coordinate(2, n) < threshold {
                            thin += 1;
                            out.site
                                .get_or_insert(xyz(i, v.stacks[id as usize].len() - 1));
                        }
                    }
                }
                let label = match s.op.as_str() {
                    "expose" => "감광 PR",
                    "ash" => "남은 표면 PR",
                    _ => "표면 PR",
                };
                out.text = if count == 0 {
                    format!("{label} 없음")
                } else {
                    format!("{label} {}–{} nm", v.coordinate(2, lo), v.coordinate(2, hi))
                };
                if thin > 0 {
                    out.text.push_str(&if s.op == "ash" {
                        format!(" · {thin}곳")
                    } else {
                        format!(" · 기준 미만 {thin}곳")
                    });
                }
            }
            "recess" if s.params.contains_key("referenceMat") => {
                if let Ok(planes) = crate::engine::reference_planes(old, s) {
                    let active = crate::engine::pattern_at(p, s, old);
                    let (mut missing, mut valid) = (0, 0);
                    for (i, (_, z)) in planes.into_iter().enumerate() {
                        let before = &old.stacks[old.ids[i] as usize];
                        if (active.is_empty() || active[i]) && before.last() == Some(&s.mat) {
                            if z == u32::MAX {
                                missing += 1;
                                out.site.get_or_insert(xyz(i, before.len() - 1));
                            } else {
                                valid += 1;
                            }
                        }
                    }
                    out.text = format!("기준막 확인 {valid}곳 · 미검출 {missing}곳");
                }
            }
            "metal" | "fill" | "cvd" | "ald" | "pvd" | "coat" => {
                match crate::compressed::void_report(v) {
                    Ok((n, _, site)) => {
                        out.text = if n == 0 {
                            "밀폐 공극 없음".into()
                        } else {
                            format!("밀폐 공극 {:.3} nm³", volume(n))
                        };
                        out.site = site;
                    }
                    Err(_) => out.text = "공극 검사 미완료".into(),
                }
                let seed = s.param("seedMat", 0.) as u8;
                if s.op == "metal" && seed != 0 {
                    let barrier = s.param("barrierMat", 0.) as u8;
                    let mask = crate::engine::pattern_at(p, s, old);
                    let top = old.height();
                    let (mut unseeded, mut missing, mut tested) = (0, 0, 0);
                    for (i, &id) in old.ids.iter().enumerate() {
                        let c = &old.stacks[id as usize];
                        if c.is_empty() || c.len() == top || (!mask.is_empty() && !mask[i]) {
                            continue;
                        }
                        tested += 1;
                        let base = c.iter().rposition(|&m| m != seed);
                        if c.last() != Some(&seed) {
                            unseeded += 1;
                            out.site.get_or_insert(xyz(i, c.len() - 1));
                        } else if barrier != 0 && base.is_none_or(|z| c[z] != barrier) {
                            missing += 1;
                            out.site.get_or_insert(xyz(i, base.unwrap_or(0)));
                        }
                    }
                    out.text
                        .push_str(&format!(" · 함몰부 {tested}열 중 시드 미노출 {unseeded}"));
                    if barrier != 0 {
                        out.text.push_str(&format!(" · 배리어 누락 {missing}"));
                    }
                }
            }
            "release" => {
                let residual: Vec<_> = v
                    .stacks
                    .iter()
                    .map(|c| c.iter().rposition(|&m| m == s.mat))
                    .collect();
                out.site = v
                    .ids
                    .iter()
                    .enumerate()
                    .find_map(|(i, &id)| residual[id as usize].map(|z| xyz(i, z)));
                out.text = format!("남은 희생막 {:.3} nm³", volume(v.stats()[s.mat as usize]));
                if s.param("undercut", 0.) == 1. {
                    out.openings = reach(&crate::engine::pattern_at(p, s, old), old, v, s.mat);
                }
            }
            "etch" | "hole" | "multi" | "develop" | "cmp" => {
                let mask = crate::engine::pattern_at(p, s, old);
                if matches!(s.op.as_str(), "etch" | "hole" | "multi") {
                    out.apertures = apertures::Apertures::measure(p, idx, old, v, &mask);
                }
                let pr = |m| matches!(m, Some(9 | 14));
                let (mut total, mut hit, mut remain, mut lost) = (0, 0, 0, 0);
                for (i, (&a, &b)) in old.ids.iter().zip(&v.ids).enumerate() {
                    if !mask.is_empty() && !mask[i] {
                        continue;
                    }
                    let before = old.stacks[a as usize].last().copied();
                    let col = &v.stacks[b as usize];
                    let after = col.last().copied();
                    if s.op == "develop" {
                        if before != Some(if s.negative { 9 } else { 14 }) {
                            continue;
                        }
                        if pr(after) {
                            remain += 1;
                            out.site.get_or_insert(xyz(i, col.len() - 1));
                        }
                    } else if s.op != "cmp" {
                        if pr(before) {
                            if pr(after) {
                                continue;
                            }
                            if lost == 0 {
                                out.site = Some(xyz(i, col.len().saturating_sub(1)));
                            }
                            lost += 1;
                        }
                        if s.op != "multi" && after == Some(s.mat) {
                            remain += 1;
                            out.site.get_or_insert(xyz(i, col.len() - 1));
                        }
                    }
                    total += 1;
                    if after == Some(stop) {
                        hit += 1;
                    }
                }
                let mut lines = vec![];
                if stop != 0 && s.op == "cmp" && v.w >= 2 && v.d >= 2 {
                    let mut bins = [(0usize, 0usize); 4];
                    for (j, &id) in v.ids.iter().enumerate() {
                        let k =
                            usize::from(j % v.w >= v.w / 2) + 2 * usize::from(j / v.w >= v.d / 2);
                        bins[k].1 += 1;
                        bins[k].0 += usize::from(v.stacks[id as usize].last() == Some(&stop));
                    }
                    let q = bins.map(|(n, d)| 100. * n as f32 / d as f32);
                    lines.push(format!(
                        "좌상 {:.0}% · 우상 {:.0}% · 좌하 {:.0}% · 우하 {:.0}%",
                        q[2], q[3], q[0], q[1]
                    ));
                }
                if stop != 0 && total > 0 {
                    lines.push(format!(
                        "정지층 노출 {:.1}% · {:.2} nm²",
                        100. * hit as f64 / total as f64,
                        hit as f64 * area
                    ));
                }
                if matches!(s.op.as_str(), "etch" | "hole" | "develop") {
                    let name = if s.op == "develop" {
                        "개구 PR 잔막"
                    } else {
                        "표면 대상막"
                    };
                    lines.push(format!("{name} {remain} / {total}곳"));
                }
                if lost > 0 {
                    lines.push(format!("PR 관통 {lost}곳"));
                }
                out.text = lines.join("\n");
            }
            _ => {}
        }
        if let Some(nm) = v.seal_nm {
            out.text
                .push_str(&format!("\n공극 증가 · 봉합 추정 {nm:.2} nm"));
        }
        if s.op == "epi" && s.param("lateralNm", 0.) > 0. {
            if let Some(i) = merge_site(old, v, s.param("seedMat", 1.) as u8) {
                out.text = "에피 성장부 연결 가능 · XY 투영".into();
                out.site = Some(xyz(i, v.stacks[v.ids[i] as usize].len().saturating_sub(1)));
            }
        }
        out
    }
}
// Label separate seed islands, then expand together through grown columns.
fn merge_site(old: &Volume, v: &Volume, seed: u8) -> Option<usize> {
    let n = v.ids.len();
    let mut labels = vec![0; n];
    let mut q = Vec::new();
    let mut head = 0;
    for (i, label) in labels.iter_mut().enumerate() {
        let c = &old.stacks[old.ids[i] as usize];
        if v.stacks[v.ids[i] as usize].len() > c.len() {
            *label = if c.last() == Some(&seed) { 1 } else { 2 };
        }
    }
    for i in 0..n {
        if labels[i] != 1 {
            continue;
        }
        labels[i] = i + 3;
        q.push(i);
        while head < q.len() {
            for j in crate::engine::neighbors(q[head], v.w, n)
                .into_iter()
                .flatten()
            {
                if labels[j] == 1 {
                    labels[j] = i + 3;
                    q.push(j);
                }
            }
            head += 1;
        }
    }
    head = 0;
    while head < q.len() {
        let i = q[head];
        head += 1;
        for j in crate::engine::neighbors(i, v.w, n).into_iter().flatten() {
            if labels[j] == 2 {
                labels[j] = labels[i];
                q.push(j);
            } else if labels[j] > 2 && labels[j] != labels[i] {
                return Some(i);
            }
        }
    }
    None
}
// Assign projected removal to the nearest connected opening in XY (grid path
// distance). This is an observable footprint, not an etchant travel time.
fn reach(mask: &[bool], old: &Volume, v: &Volume, mat: u8) -> Vec<(usize, usize)> {
    use std::collections::VecDeque;
    let mut sites = vec![(u32::MAX, u32::MAX); mask.len()];
    let mut result = Vec::new();
    let mut queue = VecDeque::new();
    for i in 0..mask.len() {
        if !mask[i] || sites[i].0 == 0 {
            continue;
        }
        let id = result.len() as u32;
        result.push((i, 0));
        sites[i] = (0, id);
        queue.push_back(i);
        while let Some(k) = queue.pop_front() {
            for j in crate::engine::neighbors(k, v.w, mask.len())
                .into_iter()
                .flatten()
            {
                if mask[j] && sites[j].0 != 0 {
                    sites[j] = (0, id);
                    queue.push_back(j);
                }
            }
        }
    }
    if result.is_empty() {
        return result;
    }
    if crate::engine::nearest_xy(v, &mut sites).is_err() {
        return vec![];
    }
    let counts = |vol: &Volume| {
        vol.stacks
            .iter()
            .map(|c| c.iter().filter(|&&m| m == mat).count())
            .collect::<Vec<_>>()
    };
    let (before, after) = (counts(old), counts(v));
    for (i, (dist, id)) in sites.into_iter().enumerate() {
        let (dist, id) = (dist as usize, id as usize);
        if before[old.ids[i] as usize] > after[v.ids[i] as usize] && dist > result[id].1 {
            result[id] = (i, dist);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn report(p: &Project) -> Outcome {
        let mut e = Engine::default();
        let i = p.steps.len() - 1;
        let a = e.run(p, i - 1).unwrap();
        let b = e.run(p, i).unwrap();
        Outcome::measure(p, i, &a, &b)
    }
    #[test]
    fn metal_seed_and_barrier_are_measured_before_fill() {
        let mut p: Project =
            serde_json::from_str(include_str!("../examples/Cu-Fill.json")).unwrap();
        p.steps[5].params.insert("barrierMat".into(), 5.);
        p.validate().unwrap();
        let r = report(&p);
        assert!(r.text.contains("배리어 누락 0"), "{}", r.text);
        assert!(!r.text.contains("시드 미노출 0"), "{}", r.text);
        p.steps[5].params.insert("barrierMat".into(), 1.);
        assert!(!report(&p).text.contains("배리어 누락 0"));
    }
    #[test]
    fn per_opening_reach_and_actual_stop_area() {
        let p: Project = serde_json::from_str(include_str!("../examples/Release.json")).unwrap();
        let r = report(&p);
        assert_eq!(
            r.openings.iter().map(|(_, d)| *d).collect::<Vec<_>>(),
            [625; 3]
        );
        assert!(r.site.is_some());
        let mut p: Project =
            serde_json::from_str(include_str!("../examples/Cu-Fill.json")).unwrap();
        p.steps.truncate(3);
        let mut s = Step::new("cmp", 8, 60., -1);
        s.params.insert("stopMat".into(), 18.);
        p.steps.push(s);
        let r = report(&p);
        assert!(r.text.contains("85.0% · 102000.00 nm²"), "{}", r.text);
    }
    #[test]
    fn pr_diagnostics_only_flag_openings_and_breakthrough() {
        let mut p: Project =
            serde_json::from_str(include_str!("../examples/Release.json")).unwrap();
        p.steps.truncate(1);
        p.steps.push(Step::new("resist", 9, 10., -1));
        p.steps.push(Step::new("expose", 9, 5., 0));
        let mut dev = Step::new("develop", 9, 5., -1);
        dev.params.insert("residueNm".into(), 2.5);
        p.steps.push(dev);
        let r = report(&p);
        assert_eq!(r.site, Some([24, 48, 24]));
        assert!(r.text.contains("1104 / 1104"));
        let mut s = Step::new("hole", 1, 5., -1);
        s.params.insert("prRatio".into(), 1.);
        p.steps.push(s);
        let r = report(&p);
        assert!(r.text.contains("PR 관통 1104곳"), "{}", r.text);
        assert_eq!(r.site, Some([24, 48, 22]));
    }
}

#[cfg(test)]
#[test]
fn adjacent_seed_growth_reports_first_bridge() {
    let mut p = example(4);
    p.masks = vec![Mask {
        name: "seed".into(),
        rects: vec![[2, 2, 6, 7], [8, 2, 12, 7]],
        ..Default::default()
    }];
    p.steps.push(Step::new("deposit", 3, 10., 0));
    let mut epi = Step::new("epi", 19, 10., -1);
    for (k, val) in [("seedMat", 3.), ("lateralNm", 5.), ("facet", 45.)] {
        epi.params.insert(k.into(), val);
    }
    p.steps.push(epi);
    let mut e = Engine::default();
    let old = e.run(&p, 1).unwrap();
    let v = e.run(&p, 2).unwrap();
    assert!(merge_site(&old, &v, 3).is_some());
    p.steps[2].params.insert("epiX".into(), 0.);
    assert!(merge_site(&old, &e.run(&p, 2).unwrap(), 3).is_none());
}
