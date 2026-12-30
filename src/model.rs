use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAT: [(&str, u32); 20] = [
    ("Air", 0xf7f9fc),
    ("Si", 0x7083a3),
    ("SiO₂", 0x98cefa),
    ("c-Si", 0x376fee),
    ("HfO₂", 0x31d6c1),
    ("TiN", 0x384665),
    ("Si₃N₄", 0x9d87f5),
    ("W", 0xffbb63),
    ("Cu", 0xf28a53),
    ("PR", 0xf277a5),
    ("Poly-Si", 0x82cf98),
    ("Al", 0xd7e4f1),
    ("n-Si", 0x27b7ee),
    ("p-Si", 0xf0777c),
    ("PR*", 0xfbd65b),
    ("NiSi", 0x3cc7a0),
    ("TaN", 0x5476bb),
    ("Ta", 0xc692da),
    ("Cu seed", 0xffb587),
    ("SiGe", 0xbe76cb),
];
// The slice visibility mask uses one bit per material, including air.
pub const MATERIAL_CAP: usize = u32::BITS as usize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Conductor,
    Insulator,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub name: String,
    pub rgb: [u8; 3],
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinetics: Option<crate::kinetics::MaterialLaw>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Materials(pub Vec<Material>);

impl Materials {
    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        MAT.len() + self.0.len()
    }
    fn custom(&self, id: usize) -> Option<&Material> {
        self.0.get(id.checked_sub(MAT.len())?)
    }
    pub fn reaction(&self, id: u8) -> crate::kinetics::MaterialLaw {
        self.custom(id as usize)
            .and_then(|m| m.kinetics)
            .unwrap_or_else(|| crate::kinetics::law(id))
    }
    pub fn name(&self, id: usize) -> &str {
        MAT.get(id)
            .map(|m| m.0)
            .or_else(|| self.custom(id).map(|m| m.name.as_str()))
            .unwrap_or("?")
    }
    pub fn rgb(&self, id: u8) -> [u8; 3] {
        let i = id as usize;
        if let Some(&(_, c)) = MAT.get(i) {
            [(c >> 16) as u8, (c >> 8) as u8, c as u8]
        } else {
            self.custom(i).map_or([160; 3], |m| m.rgb)
        }
    }
    pub fn kind(&self, id: usize) -> Kind {
        match id {
            5 | 7 | 8 | 11 | 15..=18 => Kind::Conductor,
            2 | 4 | 6 => Kind::Insulator,
            _ => self.custom(id).map_or(Kind::Other, |m| m.kind),
        }
    }
    pub fn find(&self, text: &str) -> Option<usize> {
        fn key(s: &str) -> String {
            s.trim()
                .to_lowercase()
                .replace('₂', "2")
                .replace('₃', "3")
                .replace('₄', "4")
        }
        let q = key(text);
        (0..self.len()).find(|&i| key(self.name(i)) == q)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.len() > MATERIAL_CAP {
            return Err(format!(
                "사용자 재료는 최대 {}개입니다",
                MATERIAL_CAP - MAT.len()
            ));
        }
        for (i, m) in self.0.iter().enumerate() {
            if let Some(k) = m.kinetics {
                if !(0.001..=10000.).contains(&k.rate)
                    || !(0.0..=1000.).contains(&k.threshold)
                    || !(0.0..=1.).contains(&k.stick)
                    || !(0.0001..=100.).contains(&k.preston)
                {
                    return Err(format!("{} 재료 반응 계수 범위 오류", m.name));
                }
            }
            let name = &m.name;
            if name.is_empty()
                || name.trim() != name
                || name.chars().count() > 24
                || name.chars().any(|c| c.is_control() || c == ',')
                || name.starts_with(['=', '+', '-', '@'])
                || name.parse::<usize>().is_ok()
            {
                return Err("재료 이름은 1~24자로 입력하세요. 숫자만 쓰거나 쉼표, 수식 접두사를 쓸 수 없습니다".into());
            }
            if self.find(name) != Some(MAT.len() + i) {
                return Err(format!("이미 있는 재료 이름입니다 · {name}"));
            }
        }
        Ok(())
    }
}

pub const OPS: &[(&str, &str)] = &[
    ("base", "기판"),
    ("deposit", "기본 증착"),
    ("ald", "ALD 등각 증착"),
    ("cvd", "CVD 증착"),
    ("pvd", "PVD 증착"),
    ("selective", "선택 증착"),
    ("epi", "에피 성장"),
    ("oxide", "열산화"),
    ("silicide", "실리사이드"),
    ("resist", "PR 도포"),
    ("expose", "노광"),
    ("develop", "현상"),
    ("ash", "PR 제거"),
    ("etch", "이방성 식각"),
    ("hole", "홀 식각"),
    ("multi", "다중막 식각"),
    ("wet", "등방성 식각"),
    ("lateral", "측방 식각"),
    ("release", "희생막 제거"),
    ("strip", "박막 제거"),
    ("clean", "세정"),
    ("spacer", "스페이서"),
    ("fill", "평탄 매립"),
    ("metal", "금속 매립"),
    ("cmp", "CMP 연마"),
    ("recess", "리세스"),
    ("flip", "웨이퍼 뒤집기"),
    ("coat", "등각 증착"),
    ("stack", "반복 적층"),
    ("anneal", "열처리 · 수축과 리플로우"),
];
pub fn label(op: &str) -> &'static str {
    OPS.iter().find(|x| x.0 == op).map_or("미지원", |x| x.1)
}
pub fn has_mask(op: &str) -> bool {
    !matches!(
        op,
        "base" | "cmp" | "flip" | "resist" | "develop" | "hole" | "ash"
    )
}
pub fn fixed_mat(op: &str) -> Option<u8> {
    match op {
        "resist" | "expose" | "develop" | "ash" => Some(9),
        "oxide" => Some(2),
        "silicide" => Some(15),
        _ => None,
    }
}
pub fn has_nm(op: &str) -> bool {
    !matches!(
        op,
        "expose" | "develop" | "ash" | "strip" | "flip" | "multi" | "anneal"
    )
}
type Extra = BTreeMap<String, serde_json::Value>;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Film {
    pub mat: u8,
    pub nm: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub name: String,
    pub op: String,
    pub mat: u8,
    pub nm: f32,
    pub mask: i32,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub off: bool,
    #[serde(default)]
    pub negative: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rates: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ratios: BTreeMap<u8, f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub films: Vec<Film>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<Film>,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Step {
    pub fn new(op: &str, mat: u8, nm: f32, mask: i32) -> Self {
        Self {
            name: label(op).into(),
            op: op.into(),
            mat: fixed_mat(op).unwrap_or(mat),
            nm,
            mask,
            invert: false,
            off: false,
            negative: false,
            params: BTreeMap::new(),
            rates: BTreeMap::new(),
            ratios: BTreeMap::new(),
            films: vec![],
            cap: None,
            extra: Extra::new(),
        }
    }
    pub fn has_plating_conditions(&self) -> bool {
        self.op == "metal"
            && ["seedMat", "side", "bottomPct", "topPct", "overhangPct"]
                .iter()
                .any(|k| self.params.contains_key(*k))
    }
    pub fn depth_cells(&self, u: f32) -> usize {
        let nm = match self.op.as_str() {
            "ald" if self.params.contains_key("cycles") => {
                self.param("cycles", 1.) * self.param("gpcNm", 0.1)
            }
            "etch" | "hole" => self.nm * (1. + self.param("overPct", 0.) / 100.),
            _ => self.nm,
        };
        (nm / u).round() as usize
    }
    pub fn stack_cells(&self, u: f32) -> usize {
        let cells = |nm: f32| (nm / u).round() as usize;
        let period = cells(self.nm)
            + cells(self.param("secondNm", 10.))
            + self.films.iter().map(|f| cells(f.nm)).sum::<usize>();
        period * self.param("cycles", 2.) as usize + self.cap.as_ref().map_or(0, |f| cells(f.nm))
    }
    pub fn recess_target(&self) -> bool {
        self.op == "recess" && self.param("recessTarget", 0.) == 1.
    }
    // Material at the top or a world Z plane immediately before this step.
    pub fn follows(&self) -> bool {
        self.params.contains_key("followMat")
    }
    pub fn detach_surface(&mut self) {
        self.params.remove("followMat");
        self.params.remove("followZ");
    }
    pub fn cmp_removal(&self) -> bool {
        self.op == "cmp" && self.param("cmpRemoval", 0.) == 1.
    }
    pub fn param(&self, k: &str, d: f32) -> f32 {
        *self.params.get(k).unwrap_or(&d)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Mask {
    pub name: String,
    pub rects: Vec<[usize; 4]>,
    #[serde(default)]
    pub circles: Vec<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", rename = "drawPaths")]
    pub paths: Vec<crate::outline::Outline>,
    #[serde(flatten)]
    pub extra: Extra,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Die {
    #[serde(rename = "W")]
    pub w: usize,
    #[serde(rename = "D")]
    pub d: usize,
    // Masks use a square drawing grid. Simulation cells can have different pitches.
    pub unit: f32,
    #[serde(rename = "pitchXYZ", skip_serializing_if = "Option::is_none")]
    pub pitch: Option<[f32; 3]>,
    #[serde(rename = "maxZ")]
    pub max_z: f32,
    #[serde(rename = "autoExpand", skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    // Signed world coordinates in units of 0.1 nm, independent of pitch.
    #[serde(rename = "originTenths", skip_serializing_if = "zero_origin")]
    pub origin: [i64; 2],
    #[serde(flatten)]
    pub extra: Extra,
}
fn zero_origin(o: &[i64; 2]) -> bool {
    *o == [0, 0]
}
impl Default for Die {
    fn default() -> Self {
        Self {
            w: 160,
            d: 120,
            unit: 5.,
            pitch: None,
            max_z: 900.,
            auto: false,
            origin: [0; 2],
            extra: Extra::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub version: u8,
    pub name: String,
    #[serde(default)]
    pub die: Die,
    #[serde(
        default,
        rename = "customMaterials",
        skip_serializing_if = "Materials::empty"
    )]
    pub materials: Materials,
    pub masks: Vec<Mask>,
    pub steps: Vec<Step>,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Project {
    pub fn validate(&self) -> Result<(), String> {
        self.materials.validate()?;
        let count = self.materials.len();
        let d = &self.die;
        let axes = d.axes();
        let z = axes[2];
        if self.name.trim().is_empty() {
            return Err("프로젝트 이름을 입력하세요".into());
        }
        if self.version != d.format_version()
            || d.origin.iter().any(|&n| n.unsigned_abs() > 1_000_000_000)
            || self.steps.is_empty()
            || self.steps.len() > 1024
            || self.masks.len() > 320
            || !(2..=10000).contains(&d.w)
            || !(2..=10000).contains(&d.d)
            || !axes.iter().all(|u| crate::grid::UNITS.contains(u))
            || d.unit != crate::grid::mask_pitch(axes)
            || !(1.0..=30000.).contains(&d.max_z)
            || !crate::grid::aligned(d.max_z, z)
            || d.cells() > crate::grid::MAX_CELLS
        {
            return Err("격자·공정 개수 또는 프로젝트 버전을 확인하세요".into());
        }
        let layout = d.layout();
        for m in &self.masks {
            let d = &layout;
            if m.name.trim().is_empty()
                || m.rects.len() + m.circles.len() + m.paths.len() > 4096
                || m.paths.iter().map(|a| a.points.len()).sum::<usize>() > 65536
                || m.paths.iter().any(|a| {
                    !a.valid()
                        || (m.extra.get("clipToRegion").and_then(|v| v.as_bool()) != Some(true)
                            && a.points.iter().any(|&[x, y]| {
                                x < 0. || y < 0. || x > d.w as f32 || y > d.d as f32
                            }))
                })
                || m.rects
                    .iter()
                    .any(|&[a, b, c, e]| a >= c || b >= e || c > d.w || e > d.d)
                || m.circles.iter().any(|&[x, y, r]| {
                    r <= 0.
                        || r > 100000.
                        || x.abs() > 100000.
                        || y.abs() > 100000.
                        || (m.extra.get("clipToRegion") != Some(&true.into())
                            && (x < r || y < r || x + r > d.w as f32 || y + r > d.d as f32))
                })
            {
                return Err(format!("{} 마스크 범위 오류", m.name));
            }
        }
        for (i, s) in self.steps.iter().enumerate() {
            let op = s.op.as_str();
            if label(op) == "미지원"
                || s.extra.contains_key("profile")
                || s.extra.contains_key("partner")
                || s.extra.contains_key("variable")
                || s.extra.get("locked") == Some(&true.into())
            {
                return Err(format!(
                    "{}단계 {} 미지원 공정 또는 연결·잠금 설정",
                    i + 1,
                    s.name
                ));
            }
            if s.name.trim().is_empty()
                || s.mat == 14
                || i == 0 && (s.mat as usize) < MAT.len() && !matches!(s.mat, 1 | 3 | 12 | 13)
                || (i == 0) != (op == "base")
                || (i == 0 && s.off)
                || s.mat == 0
                || s.mat as usize >= count
                || s.mask < -1
                || s.mask >= self.masks.len() as i32
                || (!has_mask(op) && s.mask >= 0)
                || s.nm < 0.
                || s.nm > if op == "multi" { 30000. } else { 10000. }
                || !crate::grid::aligned(s.nm, z)
                || (has_nm(op) && s.nm == 0. && !matches!(op, "cmp" | "recess"))
                || fixed_mat(op).is_some_and(|m| m != s.mat)
            {
                return Err(format!("{}단계 재료·격자·마스크 오류", i + 1));
            }
            for (key, v) in &s.params {
                let valid = match key.as_str() {
                    "followMat" => {
                        s.mask == -1
                            && has_mask(op)
                            && op != "expose"
                            && v.fract() == 0.
                            && (1.0..count as f32).contains(v)
                            && *v != 14.
                    }
                    "followZ" => s.follows() && (0.0..30000.0).contains(v),
                    "euclidean" => {
                        matches!(op, "ald" | "coat" | "wet" | "release" | "spacer" | "oxide")
                            && *v == 1.
                    }
                    "prAngle" => op == "expose" && (45.0..=135.).contains(v),
                    "profileCd" => matches!(op, "etch" | "hole" | "multi") && *v == 1.,
                    "topCd" | "midCd" | "bottomCd" | "roundNm" | "neckNm" | "residualNm"
                    | "interfaceNm" => {
                        matches!(op, "etch" | "hole" | "multi") && (0.0..=10000.).contains(v)
                    }
                    "tiltX" | "tiltY" => {
                        matches!(op, "etch" | "hole" | "multi") && (-45.0..=45.).contains(v)
                    }
                    "twist" => {
                        matches!(op, "etch" | "hole" | "multi") && (-360.0..=360.).contains(v)
                    }
                    "neckAt" | "bowAt" | "loadingPct" => {
                        matches!(op, "etch" | "hole" | "multi") && (0.0..=100.).contains(v)
                    }
                    "facetY" => op == "epi" && (1.0..=89.).contains(v),
                    "widthDish" => op == "cmp" && (0.0..=1000.).contains(v),
                    "overhangPct" => matches!(op, "cvd" | "metal") && (0.0..=200.).contains(v),
                    "spreadDeg" => op == "pvd" && (0.0..=85.).contains(v),
                    "scatterPct" => op == "pvd" && (0.0..=100.).contains(v),
                    "dx" | "dy" | "bias" => s.mask >= 0 && v.abs() <= 1000.,
                    "corner" => s.mask >= 0 && (0.0..=1000.).contains(v),
                    "referenceMat" => {
                        op == "recess"
                            && !s.recess_target()
                            && (1.0..count as f32).contains(v)
                            && v.fract() == 0.
                            && *v != 14.
                            && *v != s.mat as f32
                    }
                    "reachNm" => {
                        op == "recess"
                            && s.params.contains_key("referenceMat")
                            && (0.0..=50000.).contains(v)
                    }
                    "exposeNm" => {
                        op == "expose" && (z..=10000.).contains(v) && crate::grid::aligned(*v, z)
                    }
                    "ashNm" => {
                        op == "ash" && (z..=10000.).contains(v) && crate::grid::aligned(*v, z)
                    }
                    "minPrNm" => op == "resist" && (0.0..=10000.).contains(v),
                    "extraSeed" => {
                        op == "selective"
                            && (1.0..count as f32).contains(v)
                            && v.fract() == 0.
                            && *v != 14.
                    }
                    "blurNm" => op == "expose" && (0.0..=1000.).contains(v),
                    "thresholdPct" => op == "expose" && (1.0..=100.).contains(v),
                    "seedDelayNm" | "otherDelayNm" => {
                        op == "selective" && (0.0..=10000.).contains(v)
                    }
                    "shrinkPct" => op == "anneal" && (0.0..=100.).contains(v),
                    "flowPasses" => op == "anneal" && v.fract() == 0. && (0.0..=100.).contains(v),
                    "lateralPct" => {
                        matches!(op, "deposit" | "selective" | "oxide") && (1.0..=200.).contains(v)
                    }
                    "leakPct" => op == "selective" && (0.0..=100.).contains(v),
                    "roundRim" => op == "spacer" && matches!(*v, 0. | 1.),
                    "epiX" | "epiY" => op == "epi" && (0.0..=200.).contains(v),
                    "densityPct" => op == "cmp" && (-100.0..=100.).contains(v),
                    "blendNm" => matches!(op, "ald" | "cvd") && (0.0..=10000.).contains(v),
                    "overPct" => matches!(op, "etch" | "hole") && (0.0..=500.).contains(v),
                    "planarPct" => op == "resist" && (0.0..=100.).contains(v),
                    "residueNm" => op == "develop" && (0.0..=500.).contains(v),
                    "undercut" => op == "release" && s.mask >= 0 && matches!(*v, 0.0 | 1.0),
                    "gpcNm" => {
                        op == "ald" && s.params.contains_key("cycles") && (0.001..=10.).contains(v)
                    }
                    "deepPct" => op == "ald" && (0.0..=100.).contains(v),
                    "tilt" => op == "pvd" && (0.0..=85.).contains(v),
                    "direction" => op == "pvd" && v.fract() == 0. && (0.0..=3.).contains(v),
                    "consumePct" => op == "oxide" && (0.0..=100.).contains(v),
                    "wallNm" => op == "oxide" && (0.0..=500.).contains(v),
                    "footNm" => op == "spacer" && (0.0..=s.nm).contains(v),
                    "cornerNm" => op == "spacer" && (0.0..=500.).contains(v),
                    "bow" | "notch" => {
                        matches!(op, "etch" | "hole" | "multi") && (0.0..=500.).contains(v)
                    }
                    "arde" => matches!(op, "etch" | "hole" | "multi") && (0.0..=2.).contains(v),
                    "topPct" | "bottomPct" => {
                        matches!(op, "cvd" | "pvd" | "metal") && (0.0..=200.).contains(v)
                    }
                    "wallLoss" => op == "spacer" && (0.0..=500.).contains(v),
                    "clearPct" => op == "spacer" && (0.0..=300.).contains(v),
                    "lateralNm" => op == "epi" && (0.0..=500.).contains(v),
                    "facet" => op == "epi" && (1.0..=89.).contains(v),
                    "windowNm" | "densityDish" | "erosion" => {
                        op == "cmp" && (0.0..=1000.).contains(v)
                    }
                    "angle" => matches!(op, "hole" | "etch" | "multi") && (45.0..=90.).contains(v),
                    "prRatio" | "selectivity" => {
                        matches!(op, "hole" | "etch") && (0.0..=1000.).contains(v)
                    }
                    "side" => matches!(op, "cvd" | "pvd" | "metal") && (0.0..=100.).contains(v),
                    "barrierMat" => {
                        op == "metal"
                            && (1.0..count as f32).contains(v)
                            && *v != 14.
                            && v.fract() == 0.
                            && s.param("seedMat", 0.) > 0.
                            && *v != s.param("seedMat", 0.)
                    }
                    "seedMat" => {
                        matches!(op, "selective" | "epi" | "metal")
                            && (op != "metal" || *v != 14.)
                            && *v >= 1.
                            && *v < count as f32
                            && v.fract() == 0.
                    }
                    "recessTarget" => op == "recess" && (*v == 0. || *v == 1.),
                    "cmpRemoval" => op == "cmp" && (*v == 0. || *v == 1.),
                    "stopMat" => {
                        matches!(op, "cmp" | "etch" | "hole" | "multi")
                            && (1.0..count as f32).contains(v)
                            && (!matches!(op, "etch" | "hole") || *v != s.mat as f32)
                            && v.fract() == 0.
                            && *v != 14.
                    }
                    "dish" => op == "cmp" && (0.0..=500.).contains(v),
                    "secondMat" => {
                        op == "stack"
                            && (1.0..count as f32).contains(v)
                            && v.fract() == 0.
                            && *v != 14.
                    }
                    "secondNm" => {
                        op == "stack" && (z..=10000.).contains(v) && crate::grid::aligned(*v, z)
                    }
                    "cycles" => {
                        (if op == "ald" {
                            (1.0..=100000.).contains(v)
                        } else {
                            op == "stack" && (1.0..=4096.).contains(v)
                        }) && v.fract() == 0.
                    }
                    "seconds" => op == "multi" && (0.01..=36000.).contains(v),
                    _ => crate::kinetics::valid(op, key, *v),
                };
                if !valid {
                    return Err(format!("{}단계 {} 옵션 미지원 또는 범위 초과", i + 1, key));
                }
            }
            if !s.ratios.is_empty()
                && (!matches!(op, "cmp" | "hole" | "etch" | "wet")
                    || s.ratios.iter().any(|(&m, r)| {
                        !(1..count).contains(&(m as usize)) || m == 14 || !(0.0..=1000.).contains(r)
                    }))
            {
                return Err(format!("{}단계 재료별 비율 오류", i + 1));
            }
            if op == "ald"
                && (s.depth_cells(z) > d.z_limit() || s.physics() == 0 && s.depth_cells(z) == 0)
            {
                return Err(format!(
                    "{}단계 ALD 총 두께가 격자 범위를 벗어납니다",
                    i + 1
                ));
            }
            if s.films.len() > 30
                || s.films.iter().chain(&s.cap).any(|f| {
                    op != "stack"
                        || !(1..count).contains(&(f.mat as usize))
                        || f.mat == 14
                        || !(z..=10000.).contains(&f.nm)
                        || !crate::grid::aligned(f.nm, z)
                })
            {
                return Err(format!("{}단계 추가 막 재료·두께 오류", i + 1));
            }
            if op == "stack" && s.stack_cells(z) > d.z_limit() {
                return Err("반복 적층 높이가 격자 한도를 넘습니다".into());
            }
            if op == "multi"
                && (s.rates.is_empty()
                    || s.rates.iter().any(|(k, v)| {
                        !(1..count).contains(&k.parse::<usize>().unwrap_or(0))
                            || !(0.0..=10000.).contains(v)
                    }))
            {
                return Err("다중막 식각 속도를 설정하세요".into());
            }
        }
        Ok(())
    }
}
pub const EXAMPLES: &[&str] = &[
    "FinFET · Gate array",
    "Cu · 이중 배선",
    "3D NAND · 32단",
    "콘택트 · 노광",
    "새 프로젝트",
    "3D NAND · 256단",
    "3D NAND · 512단",
    "3D NAND · 1024단",
    "1조 복셀 · 정밀 적층",
    "비반복 · 16 masks",
];
pub fn example(index: usize) -> Project {
    let mut p = Project {
        version: 1,
        name: EXAMPLES[index].into(),
        die: Die {
            w: 200,
            d: 156,
            unit: 2.5,
            max_z: 1000.,
            ..Default::default()
        },
        materials: Default::default(),
        steps: vec![],
        masks: vec![],
        extra: Extra::new(),
    };
    let mut mask = |name: &str, rects: Vec<[usize; 4]>, circles: Vec<[f32; 3]>| {
        p.masks.push(Mask {
            name: name.into(),
            rects,
            circles,
            ..Default::default()
        })
    };
    let mut add = |name: &str, op: &str, mat: u8, nm: f32, m: i32, inv: bool| {
        let mut s = Step::new(op, mat, nm, m);
        s.name = name.into();
        s.invert = inv;
        p.steps.push(s)
    };
    add("실리콘 기판", "base", 1, 65., -1, false);
    match index {
        0 => {
            mask(
                "Fin · 5 lines",
                (0..5).map(|i| [6, 13 + 30 * i, 194, 23 + 30 * i]).collect(),
                vec![],
            );
            mask(
                "Gate · 3 lines",
                (0..3).map(|i| [34 + 56 * i, 5, 54 + 56 * i, 151]).collect(),
                vec![],
            );
            mask(
                "S/D · 20 sites",
                (0..20)
                    .map(|i| {
                        let (x, y) = (10 + 56 * (i % 4), 13 + 30 * (i / 4));
                        [x, y, x + 12, y + 10]
                    })
                    .collect(),
                vec![],
            );
            add("매몰 산화막", "deposit", 2, 17.5, -1, false);
            add("활성 실리콘", "deposit", 3, 90., -1, false);
            add("핀 패터닝", "etch", 3, 90., 0, true);
            add("소자 분리막", "fill", 2, 115., -1, false);
            add("게이트 절연막", "ald", 4, 5., 1, false);
            add("금속 라이너", "ald", 5, 5., 1, false);
            add("텅스텐 게이트", "fill", 7, 222.5, 1, false);
            add("질화막 스페이서", "spacer", 6, 10., -1, false);
            add("소스·드레인", "selective", 19, 15., 2, false);
            p.steps
                .last_mut()
                .unwrap()
                .params
                .insert("seedMat".into(), 3.);
            add_contact(&mut p);
        }
        1 => {
            mask(
                "M1",
                (0..5).map(|i| [0, 10 + i * 30, 200, 26 + i * 30]).collect(),
                vec![],
            );
            mask(
                "V1",
                vec![],
                (0..20)
                    .map(|i| [25. + 50. * (i % 4) as f32, 18. + 30. * (i / 4) as f32, 6.])
                    .collect(),
            );
            mask(
                "M2",
                (0..4).map(|i| [16 + i * 50, 0, 34 + i * 50, 156]).collect(),
                vec![],
            );
            add("배선 절연막", "deposit", 2, 25., -1, false);
            add("하부 구리 배선", "deposit", 8, 40., 0, false);
            add("층간 절연막", "fill", 6, 205., -1, false);
            add("비아 개구", "etch", 6, 75., 1, false);
            add("배리어", "ald", 16, 2.5, -1, false);
            add("구리 매립", "fill", 8, 225., -1, false);
            add("과잉막 연마", "cmp", 8, 205., -1, false);
            add("상부 구리 배선", "deposit", 8, 40., 2, false);
        }
        2 | 3 => {
            mask(
                "Contact",
                vec![],
                (0..15)
                    .map(|i| [20. + 40. * (i % 5) as f32, 30. + 48. * (i / 5) as f32, 13.])
                    .collect(),
            );
            if index == 2 {
                for i in 1..=32 {
                    add(&format!("절연막 {i:02}"), "deposit", 2, 7.5, -1, false);
                    add(&format!("워드라인 {i:02}"), "deposit", 7, 5., -1, false)
                }
                add("채널홀 개구", "multi", 7, 400., 0, false);
                add("메모리막", "ald", 6, 5., -1, false);
                add("채널 형성", "ald", 10, 5., -1, false);
                let s = &mut p.steps[65];
                s.rates = BTreeMap::from([("2".into(), 400.), ("7".into(), 400.)]);
            } else {
                add("층간 산화막", "deposit", 2, 115., -1, false);
                add("PR 도포", "resist", 9, 55., -1, false);
                add("마스크 노광", "expose", 9, 5., 0, false);
                add("양성 현상", "develop", 9, 5., -1, false);
                add("콘택트 식각", "hole", 2, 115., -1, false);
                add("PR 제거", "ash", 9, 5., -1, false);
                p.steps[5].params.insert("prRatio".into(), 5.);
            }
        }
        9 => return irregular(),
        8 => {
            p = example(5);
            p.name = EXAMPLES[8].into();
            p.version = 2;
            p.die.w = 4000;
            p.die.d = 2500;
            p.die.max_z = 10000.;
            p.die.pitch = Some([1., 1., 0.1]);
            p.steps[1].params.insert("cycles".into(), 495.);
            p.steps[2].nm = 9900.;
            p.steps[2].rates = BTreeMap::from([("2".into(), 9900.), ("7".into(), 9900.)]);
            for (i, c) in p.masks[0].circles.iter_mut().enumerate() {
                c[0] = ((2 * (i % 8) + 1) * p.die.w / 16) as f32;
                c[1] = ((2 * (i / 8) + 1) * p.die.d / 16) as f32;
            }
        }
        5..=7 => {
            let cycles = [256., 512., 1024.][index - 5];
            let depth = cycles * 20.;
            p.name = format!("NAND {cycles} · 2048² XY");
            p.die.w = 2048;
            p.die.d = 2048;
            p.die.unit = 1.;
            p.die.max_z = (depth + 200_f32).max(6000.);
            p.steps[0].nm = 100.;
            let mut stack = Step::new("stack", 2, 10., -1);
            stack.name = "산화막 + W · 반복".into();
            stack.params.insert("cycles".into(), cycles);
            p.steps.push(stack);
            p.masks.push(crate::model::Mask {
                name: "Channels".into(),
                circles: (0..64)
                    .map(|i| {
                        [
                            128. + 256. * (i % 8) as f32,
                            128. + 256. * (i / 8) as f32,
                            64.,
                        ]
                    })
                    .collect(),
                ..Default::default()
            });
            let mut multi = Step::new("multi", 7, depth, 0);
            if index > 5 {
                multi.params.insert("seconds".into(), depth * 60. / 5120.);
            }
            multi.rates.insert("2".into(), 5120.);
            multi.rates.insert("7".into(), 5120.);
            p.steps.push(multi);
        }
        _ => {}
    }
    p
}
// A reproducible nonperiodic load with overlapping resist-free patterns.
// Keep this separate from the repeated-stack benchmark in reported results.
fn irregular() -> Project {
    let mut p = example(4);
    p.name = "비반복 · 16 masks".into();
    p.die.w = 768;
    p.die.d = 640;
    p.die.unit = 1.;
    p.die.max_z = 512.;
    let mut seed = 14u32;
    let mut rand = |m| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) % m
    };
    for i in 0..16 {
        let mut mask = Mask {
            name: format!("M{i}"),
            ..Default::default()
        };
        for _ in 0..60 {
            let r = (8 + rand(38)) as f32;
            mask.circles
                .push([46. + rand(676) as f32, 46. + rand(548) as f32, r]);
        }
        p.masks.push(mask);
        p.steps.push(Step::new(
            "deposit",
            if i % 2 == 0 { 2 } else { 7 },
            (5 + i) as f32,
            i,
        ));
    }
    p
}
fn add_contact(p: &mut Project) {
    let mut s = Step::new("deposit", 8, 22.5, 2);
    s.name = "구리 콘택트".into();
    p.steps.push(s)
}
