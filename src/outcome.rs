// Measurements use the two actual simulation snapshots, including mask offsets.
use super::*;
#[derive(Default)]
pub(super) struct Outcome {
    pub text: String,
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
            "metal" | "fill" => match crate::compressed::void_report(v) {
                Ok((n, _, site)) => {
                    out.text = if n == 0 {
                        "밀폐 공극 없음".into()
                    } else {
                        format!("밀폐 공극 {:.3} nm³", volume(n))
                    };
                    out.site = site;
                }
                Err(_) => out.text = "공극 검사 미완료".into(),
            },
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
                    out.openings = reach(&crate::engine::pattern(p, s), old, v, s.mat);
                }
            }
            "etch" | "hole" | "multi" | "develop" | "cmp" => {
                let mask = crate::engine::pattern(p, s);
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
        out
    }
}
// Assign projected removal to the nearest connected opening in XY (grid path
// distance). This is an observable footprint, not an etchant travel time.
fn reach(mask: &[bool], old: &Volume, v: &Volume, mat: u8) -> Vec<(usize, usize)> {
    use std::collections::VecDeque;
    let mut sites = vec![(usize::MAX, usize::MAX); mask.len()];
    let mut result = Vec::new();
    let mut queue = VecDeque::new();
    for i in 0..mask.len() {
        if !mask[i] || sites[i].0 == 0 {
            continue;
        }
        let id = result.len();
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
    for (lines, len, stride, base, pitch) in [
        (v.d, v.w, 1, v.w, v.pitch[0]),
        (v.w, v.d, v.w, 1, v.pitch[1]),
    ] {
        let cost = crate::grid::ticks(pitch);
        for line in 0..lines {
            for rev in [false, true] {
                let mut prev = (usize::MAX, usize::MAX);
                for k in 0..len {
                    let i = line * base + stride * if rev { len - 1 - k } else { k };
                    sites[i] = sites[i].min((prev.0.saturating_add(cost), prev.1));
                    prev = sites[i];
                }
            }
        }
    }
    let counts = |vol: &Volume| {
        vol.stacks
            .iter()
            .map(|c| c.iter().filter(|&&m| m == mat).count())
            .collect::<Vec<_>>()
    };
    let (before, after) = (counts(old), counts(v));
    for (i, (dist, id)) in sites.into_iter().enumerate() {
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
