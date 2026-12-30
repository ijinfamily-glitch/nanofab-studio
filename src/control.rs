use super::*;
fn assign(s: &mut Step, key: Option<&str>, v: f32) {
    if let Some(k) = key {
        s.params.insert(k.to_string(), v);
    } else {
        s.nm = v;
    }
}
#[derive(Clone, Copy)]
pub(super) struct Control {
    key: Option<&'static str>,
    pub(super) value: f32,
    pub(super) step: f32,
    pub(super) max: f32,
    pub(super) unit: &'static str,
}
impl Control {
    pub(super) fn get(s: &Step, z: f32) -> Self {
        let (key, value, step, max, unit) = match s.op.as_str() {
            "multi" => (Some("seconds"), s.time_s(), 0.01, 36000., "초"),
            "ald" if s.physics() > 0 || s.params.contains_key("cycles") => (
                Some("cycles"),
                s.param("cycles", (s.nm / s.param("gpcNm", 0.1)).round()),
                1.,
                100000.,
                "회",
            ),
            _ if s.physics() > 0 && s.op != "spacer" => {
                (Some("timeSec"), s.time_s(), 0.01, 36000., "초")
            }
            _ => (None, s.nm, z, 10000., "nm"),
        };
        Self {
            key,
            value,
            step,
            max,
            unit,
        }
    }
    pub(super) fn set(self, s: &mut Step, val: f32) {
        assign(
            s,
            self.key,
            if self.step == 0.01 {
                (val * 1000.).round() / 1000.
            } else {
                crate::grid::snap(val, self.step)
            },
        );
    }
}
