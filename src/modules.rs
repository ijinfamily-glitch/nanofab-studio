use super::*;
use std::collections::BTreeMap;
const STAIRS: &str = include_str!("../examples/NAND-Stairs.json");
const DRAM: &str = include_str!("../examples/Physics-DRAM.json");
const NAND: &str = include_str!("../examples/Physics-NAND.json");
pub(super) const PACKS: &[(&str, &str, usize, usize, f32)] = &[
    ("DRAM · 매립 워드라인부터 원통형 전극까지", DRAM, 2, 35, 75.),
    ("DRAM · 활성 영역과 매립 워드라인", DRAM, 2, 11, 75.),
    ("DRAM · 비트라인과 저장 노드 접속", DRAM, 12, 20, 120.),
    ("DRAM · 몰드와 지지층부터 상부 전극까지", DRAM, 21, 35, 180.),
    ("DRAM · 몰드 적층과 깊은 홀 식각", DRAM, 21, 25, 180.),
    ("DRAM · TiN 하부 전극과 분리 CMP", DRAM, 26, 28, 480.),
    ("DRAM · 지지층 개방과 몰드 제거", DRAM, 29, 32, 480.),
    ("DRAM · High-k와 상부 전극", DRAM, 33, 35, 480.),
    ("NAND · 12쌍 적층부터 채널까지", NAND, 2, 7, 30.),
    ("NAND · 산화막 / 질화막 적층", NAND, 2, 2, 30.),
    ("NAND · 채널 홀 식각", NAND, 3, 3, 210.),
    ("NAND · ONO와 채널 증착", NAND, 4, 7, 210.),
    ("NAND · 게이트 치환부터 계단형 접속까지", STAIRS, 2, 16, 30.),
    ("NAND · Slit과 게이트 치환", STAIRS, 2, 8, 30.),
    ("NAND · 계단 형성", STAIRS, 9, 13, 160.),
    ("NAND · 워드라인 접속", STAIRS, 14, 16, 160.),
];
pub(super) fn insert(
    p: &Project,
    i: usize,
    id: usize,
    height: f32,
) -> Result<(Project, usize), String> {
    let (name, src, start, end, baseline) = PACKS[id];
    let source: Project = serde_json::from_str(src).map_err(|e| e.to_string())?;
    let mut q = p.clone();
    let die = p.die.layout();
    let scale = [
        die.w as f32 / source.die.w as f32,
        die.d as f32 / source.die.d as f32,
    ];
    let mut masks = BTreeMap::new();
    let mut steps = source.steps[start - 1..end].to_vec();
    let z = p.die.axes()[2];
    let snap = |n: f32| crate::grid::snap(n, z).max(z);
    let mut ids = BTreeMap::new();
    for (j, m) in source.materials.0.iter().enumerate() {
        let old = (j + MAT.len()) as u8;
        if !steps
            .iter()
            .any(|s| s.mat == old || s.rates.contains_key(&old.to_string()))
        {
            continue;
        }
        let index = if let Some(k) = q.materials.0.iter().position(|a| a.name == m.name) {
            if q.materials.0[k].kind != m.kind {
                return Err(format!("{} 재료 분류가 다릅니다.", m.name));
            }
            k + MAT.len()
        } else {
            q.materials.0.push(m.clone());
            q.materials.len() - 1
        };
        ids.insert(old, index as u8);
    }
    for s in &mut steps {
        s.mat = *ids.get(&s.mat).unwrap_or(&s.mat);
        s.rates = std::mem::take(&mut s.rates)
            .into_iter()
            .map(|(k, v)| {
                let id = k.parse::<u8>().unwrap();
                (ids.get(&id).unwrap_or(&id).to_string(), v)
            })
            .collect();
        if s.mask >= 0 {
            s.mask = *masks.entry(s.mask).or_insert_with(|| {
                let mut m = source.masks[s.mask as usize].clone();
                for rect in &mut m.rects {
                    for (j, x) in rect.iter_mut().enumerate() {
                        *x = (*x as f32 * scale[j % 2]).round() as usize
                    }
                }
                for [x, y, r] in &mut m.circles {
                    *x *= scale[0];
                    *y *= scale[1];
                    *r *= scale[0].min(scale[1]);
                }
                m.name = format!("{} · {}", m.name, q.masks.len() + 1);
                q.masks.push(m);
                (q.masks.len() - 1) as i32
            });
        }
        s.nm = snap(
            s.nm + if matches!(s.op.as_str(), "fill" | "cmp") {
                height - baseline
            } else {
                0.
            },
        );
        if let Some(b) = s.params.get_mut("secondNm") {
            *b = snap(*b);
        }
        s.extra.insert("nativeGroup".into(), name.into());
    }
    let next = i + steps.len();
    q.steps.splice(i + 1..i + 1, steps);
    q.validate()?;
    Ok((q, next))
}
