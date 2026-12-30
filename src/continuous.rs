// A recipe can be divided into rows without stripping the mask, re-seeding,
// or resetting the surface transport. Keep the rows independently editable
// and evaluate each requested prefix from the beginning of its exposure.
use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum Amount {
    Thickness,
    Seconds,
    Cycles,
}

fn quantity(s: &Step) -> Option<Amount> {
    if s.off || s.follows() {
        return None;
    }
    match s.op.as_str() {
        "selective" | "deposit" if s.params.contains_key("lateralPct") => Some(Amount::Thickness),
        "ald" if s.physics() > 0 => Some(Amount::Cycles),
        "metal" | "epi" | "wet" | "release" | "coat" | "cvd" | "pvd" if s.physics() > 0 => {
            Some(Amount::Seconds)
        }
        _ => None,
    }
}

fn continues(a: &Step, b: &Step) -> bool {
    let Some(amount) = quantity(a) else {
        return false;
    };
    if a.op != b.op
        || b.off
        || b.follows()
        || a.mat != b.mat
        || a.mask != b.mask
        || a.invert != b.invert
        || a.ratios != b.ratios
        || a.rates != b.rates
    {
        return false;
    }
    let key = match amount {
        Amount::Thickness => "",
        Amount::Seconds => "timeSec",
        Amount::Cycles => "cycles",
    };
    // Choosing the default Si seed explicitly is equivalent to leaving it
    // implicit. barrierMat was only used by the old inspection report.
    let relevant = |&(k, v): &(&String, &f32)| {
        k != key
            && k != "barrierMat"
            && !(k == "seedMat" && *v == 1. && matches!(a.op.as_str(), "selective" | "epi"))
    };
    a.params
        .iter()
        .filter(relevant)
        .eq(b.params.iter().filter(relevant))
}

// A true bit means the boundary after this row lies inside one exposure.
// The cache and the evaluator must agree even when disabled rows intervene.
pub(super) fn boundaries(steps: &[Step]) -> Vec<bool> {
    let mut inside = vec![false; steps.len()];
    let mut previous = None;
    for (i, s) in steps.iter().enumerate().filter(|(_, s)| !s.off) {
        if let Some(j) = previous {
            if continues(&steps[j], s) {
                inside[j..i].fill(true);
            }
        }
        previous = Some(i);
    }
    inside
}

pub(super) fn exposure(steps: &[Step]) -> Cow<'_, Step> {
    let first = &steps[0];
    if steps.len() == 1 {
        return Cow::Borrowed(first);
    }
    let mut step = first.clone();
    let sum = |amount: fn(&Step) -> f32| {
        steps
            .iter()
            .filter(|s| !s.off)
            .map(|s| f64::from(amount(s)))
            .sum::<f64>() as f32
    };
    match quantity(first).expect("continuous recipe") {
        Amount::Thickness => step.nm = sum(|s| s.nm),
        Amount::Seconds => {
            step.params.insert("timeSec".into(), sum(Step::time_s));
        }
        Amount::Cycles => {
            // nominal() also supports older ALD rows specified in nm.
            step.nm = sum(Step::nominal);
            step.params.remove("cycles");
        }
    }
    Cow::Owned(step)
}
