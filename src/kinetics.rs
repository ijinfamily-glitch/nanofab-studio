// Feature-scale, dimensionless transport and reference-rate recipes. Values
// are editable demonstration coefficients, not foundry or tool data.
use crate::model::Step;
pub const OPS: &[&str] = &[
    "etch", "hole", "multi", "ald", "coat", "cvd", "pvd", "metal", "wet", "release", "spacer",
    "cmp", "oxide", "epi",
];
pub fn supported(op: &str) -> bool {
    OPS.contains(&op)
}
pub fn valid(op: &str, key: &str, v: f32) -> bool {
    if !supported(op) || !v.is_finite() {
        return false;
    }
    let dry = matches!(op, "etch" | "hole" | "multi" | "spacer");
    let range = match key {
        "sideBow" | "sideNeck" | "sideTaper" if matches!(op, "etch" | "hole" | "multi") => (0., 1.),
        "shapeDepth" if matches!(op, "etch" | "hole" | "multi") => (0.1, 100000.),
        "wallRatio" if matches!(op, "ald" | "coat" | "cvd" | "metal") => (0., 2.),
        "gapLip" if matches!(op, "cvd" | "metal") => (0., 2.),
        "padMix" if op == "cmp" => (-1., 1.),
        "loadingPct" if matches!(op, "etch" | "multi" | "hole") => (0., 95.),
        "loadingNm" if matches!(op, "etch" | "multi" | "hole") => (1., 1000.),
        "depthLoss" if matches!(op, "ald" | "cvd" | "coat") => (0., 3.),
        "interfaceBoost" if matches!(op, "wet" | "release") => (0., 3.),
        "footShield" | "rimClear" if op == "spacer" => (0., 1.),
        "padDish" | "padErosion" if op == "cmp" => (0., 2.),
        "physics" => return matches!(v, 1. | 2.),
        "timeSec" if !matches!(op, "multi" | "ald" | "spacer") => (0.001, 36000.),
        "rateNm" if !matches!(op, "multi" | "ald" | "spacer" | "oxide" | "cmp") => (0.001, 10000.),
        "stick" if !matches!(op, "cmp" | "epi" | "oxide") => (0., 1.),
        "dose" if matches!(op, "ald" | "spacer") => (0., 200.),
        "purge" if matches!(op, "ald" | "spacer") => (0., 100.),
        "stopLateral" if dry => (0., 5.),
        "ionEv" if dry => (0., 2000.),
        "thresholdEv" if dry => (0., 1000.),
        "ionFlux" | "neutralFlux" if dry => (0., 10.),
        "coneDeg" if dry || op == "pvd" => (0., 80.),
        "passivation" if dry => (0., 50.),
        "chemical" if dry => (0., 1.),
        "reflect" if dry || op == "pvd" => (0., 1.),
        "rotation" if op == "pvd" => return matches!(v, 0. | 1.),
        "sputter" if op == "pvd" => (0., 1.),
        "enhance" if op == "metal" => (0., 5.),
        "tempC" if matches!(op, "oxide" | "wet" | "release" | "cvd" | "epi") => (0., 1400.),
        "activation" if matches!(op, "oxide" | "wet" | "release" | "cvd" | "epi") => (0., 4.),
        "factor" if matches!(op, "wet" | "release") => (0., 10.),
        "parabolic" if op == "oxide" => (0.001, 100000.),
        "linearNm" if op == "oxide" => (0.001, 10000.),
        "speedMs" if op == "cmp" => (0., 10.),
        "pressureKpa" if op == "cmp" => (0., 500.),
        "preston" if op == "cmp" => (0., 100.),
        "compliance" if op == "cmp" => (0.1, 10000.),
        "r110" | "r111" if op == "epi" => (0.01, 3.),
        _ => return false,
    };
    (range.0..=range.1).contains(&v)
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MaterialLaw {
    pub rate: f32,
    pub threshold: f32,
    pub stick: f32,
    pub preston: f32,
}
pub fn law(m: u8) -> MaterialLaw {
    let (rate, threshold, stick, preston) = match m {
        1 | 3 | 12 | 13 => (90., 15., 0.025, 0.029),
        2 => (100., 25., 0.04, 0.05),
        4 => (24., 45., 0.09, 0.01),
        6 => (70., 30., 0.03, 0.014),
        5 | 16 | 17 => (35., 40., 0.07, 0.018),
        8 | 18 => (60., 30., 0.05, 0.12),
        7 | 11 => (55., 30., 0.08, 0.07),
        9 | 14 => (150., 8., 0.1, 0.06),
        _ => (60., 25., 0.05, 0.05),
    };
    MaterialLaw {
        rate,
        threshold,
        stick,
        preston,
    }
}
pub fn reference_temp(op: &str) -> f32 {
    match op {
        "oxide" => 1000.,
        "epi" => 700.,
        "cvd" => 400.,
        _ => 25.,
    }
}
pub fn arrhenius(s: &Step) -> f32 {
    let base = reference_temp(&s.op) + 273.15;
    let t = s.param("tempC", base - 273.15) + 273.15;
    let activation = s.param("activation", if s.op == "oxide" { 1.23 } else { 0.25 });
    ((1. / base - 1. / t) * activation / 8.617_333e-5).exp()
}
pub fn ref_rate(s: &Step) -> f32 {
    match s.op.as_str() {
        "cmp" => {
            s.param("preston", law(s.mat).preston)
                * s.param("pressureKpa", 20.)
                * s.param("speedMs", 1.)
                * 60.
        }
        "oxide" => s.param("parabolic", 120.) / s.param("linearNm", 100.),
        "etch" | "hole" => s.param("rateNm", law(s.mat).rate),
        _ => s.param("rateNm", 60.),
    }
}
impl Step {
    // Explicit process settings take precedence over material defaults.
    pub fn with_reaction(&self, materials: &crate::model::Materials) -> Self {
        let mut resolved = self.clone();
        let props = materials.reaction(self.mat);
        if matches!(self.op.as_str(), "etch" | "hole") {
            resolved.params.entry("rateNm".into()).or_insert(props.rate);
            resolved.params.entry("stick".into()).or_insert(props.stick);
        }
        if self.op == "cmp" {
            resolved
                .params
                .entry("preston".into())
                .or_insert(props.preston);
        }
        resolved
    }

    pub fn physics(&self) -> u8 {
        self.param("physics", 0.) as u8
    }
    pub fn time_s(&self) -> f32 {
        if self.op == "multi" {
            self.param("seconds", 60.)
        } else {
            self.param(
                "timeSec",
                (self.nm * 60.
                    / match self.op.as_str() {
                        "cmp" => law(self.mat).preston * 1200.,
                        "oxide" => 1.2,
                        "etch" | "hole" => law(self.mat).rate,
                        _ => 60.,
                    })
                .clamp(0.001, 36000.),
            )
        }
    }
    pub fn nominal(&self) -> f32 {
        let t = self.time_s() / 60.;
        match self.op.as_str() {
            "ald" => self
                .params
                .get("cycles")
                .map_or(self.nm, |&c| c * self.param("gpcNm", 0.1)),
            "spacer" => self.nm,
            "multi" => self.rates.values().copied().fold(0., f32::max) * t,
            "oxide" => oxide_delta(self, 0.),
            "wet" | "release" => ref_rate(self) * t * arrhenius(self) * self.param("factor", 1.),
            "cvd" | "epi" => ref_rate(self) * t * arrhenius(self),
            _ => ref_rate(self) * t,
        }
    }
}
pub fn oxide_delta(s: &Step, old: f32) -> f32 {
    let a = s.param("linearNm", 100.) + 2. * old;
    let bt = s.param("parabolic", 120.) * arrhenius(s) * s.time_s() / 60.;
    2. * bt / ((a * a + 4. * bt).sqrt() + a)
}
