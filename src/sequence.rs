use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Sequence {
    pub mode: usize,
    pub folded: BTreeSet<String>,
    pub moved: bool,
    pub trace: Option<[usize; 3]>,
}
#[derive(Clone, Copy)]
pub(super) struct Drag(pub usize);

pub(super) fn group(step: &Step) -> &str {
    step.extra
        .get("nativeGroup")
        .and_then(|g| g.as_str())
        .unwrap_or("")
}

// The insertion point is a gap in the original order, before any rows are removed.
pub(super) fn reorder(
    steps: &mut Vec<Step>,
    selected: &mut BTreeSet<usize>,
    source: usize,
    gap: usize,
    block: bool,
) -> Option<usize> {
    if source == 0 || source >= steps.len() || gap == 0 || gap > steps.len() {
        return None;
    }
    let moving = |i: &usize| {
        *i == source || (block && *i > 0 && selected.contains(&source) && selected.contains(i))
    };
    let mut order: Vec<_> = (0..gap).filter(|i| !moving(i)).collect();
    order.extend((1..steps.len()).filter(moving));
    order.extend((gap..steps.len()).filter(|i| !moving(i)));
    if order.iter().copied().eq(0..steps.len()) {
        return None;
    }
    let next = order.iter().position(|&i| i == source)?;
    *selected = order
        .iter()
        .enumerate()
        .filter_map(|(i, old)| selected.contains(old).then_some(i))
        .collect();
    let mut old: Vec<_> = steps.drain(..).map(Some).collect();
    steps.extend(order.into_iter().map(|i| old[i].take().unwrap()));
    Some(next)
}

impl Studio {
    pub(super) fn end(&self) -> usize {
        if self.sequence.mode == 1 {
            self.p.steps.len() - 1
        } else {
            self.index
        }
    }
    pub(super) fn move_rows(&mut self, source: usize, gap: usize, block: bool) {
        if let Some(i) = reorder(
            &mut self.p.steps,
            &mut self.batch.selected,
            source,
            gap,
            block,
        ) {
            self.sequence.moved = true;
            self.jump(i);
            self.play = None;
        }
    }
    pub(super) fn sequence_bar(&mut self, ui: &mut Ui) {
        let old = self.sequence.mode;
        let width = (ui.available_width() - 6.) / 3.;
        segment(
            ui,
            &["단계", "최종 고정", "전후 비교"],
            &mut self.sequence.mode,
            width,
        );
        if old != self.sequence.mode {
            self.play = None;
            self.reference = None;
            if self.sequence.mode == 2 {
                self.mode = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrows_follow_selected_steps_and_block_drag_preserves_order() {
        let mut p = example(0);
        let original = p.steps.clone();
        let mut selected = BTreeSet::from([2, 3]);
        assert_eq!(reorder(&mut p.steps, &mut selected, 2, 1, false), Some(1));
        assert_eq!(selected, BTreeSet::from([1, 3]));
        assert_eq!(reorder(&mut p.steps, &mut selected, 3, 6, true), Some(5));
        assert_eq!(selected, BTreeSet::from([4, 5]));
        assert_eq!(p.steps[4..6], original[2..4]);
        assert_eq!(p.steps[0], original[0]);
        assert!(reorder(&mut p.steps, &mut selected, 0, 7, true).is_none());
        assert!(reorder(&mut p.steps, &mut selected, 1, 0, false).is_none());
        assert!(reorder(&mut p.steps, &mut selected, 4, 5, true).is_none());
    }
}
