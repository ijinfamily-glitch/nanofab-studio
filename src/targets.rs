use super::*;
use crate::runtime;
use serde::{Deserialize, Serialize};
const KEY: &str = "nativeTargets";
type Hit = (f32, [usize; 3]);
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) enum Metric {
    #[default]
    Bottom,
    Depth,
    Film,
    Side,
    Loss,
    Void,
    Thin,
    Deep,
    Gap,
    Landing,
}
impl Metric {
    pub(super) const ALL: [Self; 10] = [
        Self::Bottom,
        Self::Depth,
        Self::Film,
        Self::Side,
        Self::Loss,
        Self::Void,
        Self::Thin,
        Self::Deep,
        Self::Gap,
        Self::Landing,
    ];
    pub(super) fn label(self) -> &'static str {
        use Metric::*;
        match self {
            Bottom => "바닥 CD",
            Depth => "홀 깊이",
            Film => "잔여막 Z 합",
            Side => "측벽 두께",
            Loss => "막 손실",
            Void => "밀폐 공극",
            Thin => "최소 막 두께",
            Deep => "최대 홀 깊이",
            Landing => "최저 도달률",
            Gap => "최소 개구 간격",
        }
    }
    pub(super) fn hint(self) -> &'static str {
        use Metric::*;
        match self {
            Bottom | Depth => "지정한 열의 노출 표면에서 양쪽이 막힌 개구를 측정합니다.",
            Film => "지정한 열에서 선택한 재료의 모든 층을 더합니다.",
            Side => "지정한 XYZ를 지나는 선택 재료의 연속 폭을 측정합니다.",
            Loss => "직전 단계 대비 지정한 열의 선택 재료 총 두께 감소량입니다.",
            Void => "전체 구조에서 선택한 재료와 면을 맞댄 밀폐 공극이 있으면 실패합니다.",
            Thin => "전체 구조에서 선택한 재료의 가장 얇은 연속 수직막을 찾습니다.",
            Deep => "모든 행에서 양옆 표면보다 낮은 곳 중 최대 깊이를 찾습니다.",
            Landing => {
                "활성 개구별 목표면 도달 면적 비율 중 최솟값입니다. 식각 단계에서 설정하세요."
            }
            Gap => "모든 행에서 양옆이 높은 연속 평탄 바닥 중 최소 폭을 찾습니다.",
        }
    }
    pub(super) fn material(self) -> bool {
        matches!(
            self,
            Self::Film | Self::Side | Self::Loss | Self::Void | Self::Thin
        )
    }
    pub(super) fn global(self) -> bool {
        matches!(
            self,
            Self::Void | Self::Thin | Self::Deep | Self::Gap | Self::Landing
        )
    }
    pub(super) fn axial(self) -> bool {
        matches!(
            self,
            Self::Bottom | Self::Depth | Self::Side | Self::Deep | Self::Gap
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Goal {
    pub metric: Metric,
    pub xyz: [f32; 3],
    pub mat: u8,
    pub yz: bool,
    pub min: bool,
    pub limit: f32,
}
impl Default for Goal {
    fn default() -> Self {
        Self {
            metric: Metric::Bottom,
            xyz: [0.; 3],
            mat: 2,
            yz: false,
            min: true,
            limit: 15.,
        }
    }
}
pub(super) struct Row {
    pub stage: usize,
    pub index: usize,
    pub goal: Goal,
    pub hit: Result<Hit, String>,
}
impl Row {
    pub fn pass(&self) -> bool {
        self.hit.as_ref().is_ok_and(|&(n, _)| {
            if self.goal.metric == Metric::Void {
                n == 0.
            } else if self.goal.min {
                n + 0.0001 >= self.goal.limit
            } else {
                n <= self.goal.limit + 0.0001
            }
        })
    }
}
pub(super) fn read(s: &Step) -> Vec<Goal> {
    s.extra
        .get(KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}
pub(super) fn write(s: &mut Step, a: Vec<Goal>) {
    if a.is_empty() {
        s.extra.remove(KEY);
    } else {
        s.extra.insert(KEY.into(), serde_json::json!(a));
    }
}
fn film(v: &Volume, x: usize, y: usize, m: u8) -> f32 {
    v.col(x, y).iter().filter(|&&a| a == m).count() as f32 * v.unit
}
pub(super) fn thin(v: &Volume, m: u8) -> Result<Hit, String> {
    let mut best = None;
    let mut seen = vec![false; v.stacks.len()];
    for (i, &id) in v.ids.iter().enumerate() {
        if i % 65536 == 0 {
            runtime::check()?
        }
        if std::mem::replace(&mut seen[id as usize], true) {
            continue;
        }
        let mut z = 0;
        for run in v.stacks[id as usize].chunk_by(|a, b| a == b) {
            if run[0] == m && best.is_none_or(|(n, _)| run.len() < n) {
                best = Some((run.len(), [i % v.w, i / v.w, z]));
            }
            z += run.len();
        }
    }
    best.map(|(n, pos)| (n as f32 * v.unit, pos))
        .ok_or("선택 재료 없음".into())
}
fn pore(v: &Volume, m: u8) -> Result<Hit, String> {
    let present: Vec<_> = v.stacks.iter().map(|s| s.contains(&m)).collect();
    if !v.ids.iter().any(|&id| present[id as usize]) {
        return Err("선택 재료 없음".into());
    }
    if v.stacks.iter().any(|s| s.contains(&0)) {
        let (pool, ids) = crate::compressed::outside(v)?;
        let holes: Vec<Vec<_>> = pool
            .iter()
            .map(|col| {
                col.iter()
                    .enumerate()
                    .filter_map(|(z, &a)| (a == 0).then_some(z))
                    .collect()
            })
            .collect();
        for (i, id) in ids.into_iter().enumerate() {
            if i % 8192 == 0 {
                runtime::check()?
            }
            let (x, y) = (i % v.w, i / v.w);
            for &z in &holes[id as usize] {
                if v.at(x, y, z + 1) == m
                    || z > 0 && v.at(x, y, z - 1) == m
                    || crate::engine::neighbors(i, v.w, v.ids.len())
                        .into_iter()
                        .flatten()
                        .any(|j| v.at(j % v.w, j / v.w, z) == m)
                {
                    return Ok((1., [x, y, z]));
                }
            }
        }
    }
    Ok((0., [0; 3]))
}
pub(super) fn extrema(v: &Volume, yz: bool, deep: bool) -> Result<Hit, String> {
    let (n, rows) = if yz { (v.d, v.w) } else { (v.w, v.d) };
    let mut best: Option<Hit> = None;
    let mut h = vec![0; n];
    let mut right = vec![0; n];
    for j in 0..rows {
        if j % 32 == 0 {
            runtime::check()?
        }
        let xy = |i| if yz { (j, i) } else { (i, j) };
        let mut max = 0;
        for i in (0..n).rev() {
            let (x, y) = xy(i);
            h[i] = v.col(x, y).len();
            right[i] = max;
            max = max.max(h[i]);
        }
        let mut left = 0;
        let mut a = 0;
        while a < n {
            let mut b = a + 1;
            while b < n && h[b] == h[a] {
                b += 1
            }
            let depth = left.min(right[a]).saturating_sub(h[a]);
            if depth > 0 && (deep || (a > 0 && b < n && h[a - 1] > h[a] && h[b] > h[a])) {
                let val = if deep {
                    depth as f32 * v.unit
                } else {
                    (b - a) as f32 * v.pitch[usize::from(yz)]
                };
                if best.is_none_or(|(prev, _)| if deep { val > prev } else { val < prev }) {
                    let (x, y) = xy((a + b) / 2);
                    best = Some((val, [x, y, h[a].saturating_sub(1)]));
                }
            }
            left = left.max(h[a]);
            a = b;
        }
    }
    best.ok_or("개구 없음".into())
}
impl Goal {
    fn measure(&self, v: &Volume, prev: Option<&Volume>) -> Result<Hit, String> {
        use Metric::*;
        let m = self.mat;
        if self.metric.material() && (m == 0 || m as usize >= v.materials.len()) {
            return Err("재료 확인".into());
        }
        match self.metric {
            Thin => return thin(v, m),
            Void => return pore(v, m),
            Gap | Deep => return extrema(v, self.yz, self.metric == Deep),
            _ => (),
        }
        let mut site = [0; 3];
        for (i, c) in site.iter_mut().enumerate() {
            let q = (self.xyz[i] - v.coordinate(i, 0)) / v.pitch[i];
            if q < -0.0001 {
                return Err("좌표 범위 밖".into());
            }
            *c = (q + 0.0001).floor() as usize;
        }
        let [x, y, z] = site;
        if x >= v.w || y >= v.d {
            return Err("좌표 범위 밖".into());
        }
        let (a, b, n) = if self.yz { (y, x, v.d) } else { (x, y, v.w) };
        let col = v.col(x, y);
        let mut mark = col.len().saturating_sub(1);
        let value = match self.metric {
            Bottom | Depth => {
                let hole = crate::inspect::opening_axis(v, a, b, self.yz).ok_or("개구 없음")?;
                if self.metric == Depth {
                    hole.depth
                } else {
                    hole.cd[2]
                }
            }
            Film | Loss => {
                let t = film(v, x, y, m);
                if let Some(k) = col.iter().rposition(|&a| a == m) {
                    mark = k;
                }
                if self.metric == Film {
                    t
                } else {
                    let before = film(prev.ok_or("직전 단계 없음")?, x, y, m);
                    if before == 0. {
                        return Err("직전 막 없음".into());
                    }
                    (before - t).max(0.)
                }
            }
            Side => {
                let at = |i| {
                    if self.yz {
                        v.at(b, i, z)
                    } else {
                        v.at(i, b, z)
                    }
                };
                if z >= v.height() {
                    return Err("Z 범위 밖".into());
                }
                mark = z;
                let width = (0..a).rev().take_while(|&i| at(i) == m).count()
                    + (a..n).take_while(|&i| at(i) == m).count();
                if at(a) == m {
                    width as f32 * v.pitch[usize::from(self.yz)]
                } else {
                    0.
                }
            }
            _ => unreachable!(),
        };
        Ok((value, [x, y, mark]))
    }
}
pub(super) fn evaluate(engine: &mut Engine, p: &Project, end: usize) -> Vec<Row> {
    let mut rows = vec![];
    for (stage, s) in p.steps.iter().take(end + 1).enumerate() {
        let goals = read(s);
        if goals.is_empty() {
            continue;
        }
        let prev = if stage > 0
            && goals
                .iter()
                .any(|g| matches!(g.metric, Metric::Loss | Metric::Landing))
        {
            engine.run(p, stage - 1).ok()
        } else {
            None
        };
        let v = engine.run(p, stage);
        for (index, goal) in goals.into_iter().enumerate() {
            if runtime::check().is_err() {
                return vec![];
            }
            let hit = if s.off {
                Err("공정 꺼짐".into())
            } else if goal.metric == Metric::Landing {
                prev.as_deref()
                    .zip(v.as_deref().ok())
                    .ok_or_else(|| "전후 구조 없음".to_owned())
                    .and_then(|(old, new)| {
                        let mask = crate::engine::pattern_at(p, s, old);
                        apertures::Apertures::measure(p, stage, old, new, &mask)
                            .rows
                            .iter()
                            .map(|r| (100. * r.hit as f32 / r.area as f32, r.site))
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                            .ok_or("활성 개구 없음".into())
                    })
            } else {
                v.as_ref()
                    .map_err(Clone::clone)
                    .and_then(|a| goal.measure(a, prev.as_deref()))
            };
            rows.push(Row {
                stage,
                index,
                goal,
                hit,
            });
        }
    }
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        serde_json::from_str(include_str!("../examples/Target-DOE.json")).unwrap()
    }
    #[test]
    fn targets_follow_recipe_and_world_coordinates() {
        let mut p = project();
        let mut e = Engine::default();
        let rows = evaluate(&mut e, &p, 4);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].hit, Ok((20., [65, 55, 26])));
        assert_eq!(rows[1].hit.as_ref().unwrap().0, 3.);
        assert!(!rows[1].pass());
        assert!(rows[2].pass());
        p.steps[3].nm = 58.;
        let rows = evaluate(&mut e, &p, 3);
        assert!(rows.iter().all(Row::pass));
        let mut v = (*e.run(&p, 3).unwrap()).clone();
        v.origin = [-100, 0];
        let mut g = rows[0].goal.clone();
        g.xyz[0] -= 10.;
        assert_eq!(g.measure(&v, None).unwrap().0, 20.);
        g.xyz[0] = -11.;
        assert!(g.measure(&v, None).is_err());
        assert!(evaluate(&mut e, &p, 2).is_empty());
        p.steps[3].off = true;
        assert!(evaluate(&mut e, &p, 3).iter().all(|r| !r.pass()));
    }
    #[test]
    fn material_specific_closed_void_and_open_channel() {
        let mut v = (*Engine::default().run(&project(), 1).unwrap()).clone();
        v.w = 3;
        v.d = 3;
        v.ids = vec![0; 9];
        v.ids[4] = 1;
        v.stacks = vec![vec![1, 7, 7, 7], vec![1, 7, 0, 7], vec![1, 7]];
        assert_eq!(pore(&v, 7).unwrap(), (1., [1, 1, 2]));
        assert_eq!(pore(&v, 1).unwrap().0, 0.);
        assert!(pore(&v, 2).is_err());
        v.ids[3] = 2;
        assert_eq!(pore(&v, 7).unwrap().0, 0.);
    }
    #[test]
    fn structural_extremes_honor_axis_pitch_and_loss() {
        let mut v = (*Engine::default().run(&project(), 1).unwrap()).clone();
        v.w = 5;
        v.d = 3;
        v.ids = vec![0; 15];
        v.ids[6] = 1;
        v.ids[7] = 1;
        v.ids[8] = 1;
        v.stacks = vec![vec![1, 6, 6, 6], vec![1, 6]];
        v.pitch = [2., 3., 1.];
        assert_eq!(thin(&v, 6).unwrap(), (1., [1, 1, 1]));
        assert_eq!(extrema(&v, false, true).unwrap().0, 2.);
        assert_eq!(extrema(&v, false, false).unwrap().0, 6.);
        assert_eq!(extrema(&v, true, false).unwrap().0, 3.);
        let mut g = Goal {
            metric: Metric::Side,
            xyz: [4., 3., 1.],
            mat: 6,
            ..Default::default()
        };
        assert_eq!(g.measure(&v, None).unwrap().0, 10.);
        let mut prev = v.clone();
        prev.ids[7] = 0;
        g.metric = Metric::Loss;
        assert_eq!(g.measure(&v, Some(&prev)).unwrap().0, 2.);
    }
}
