use super::*;
use std::collections::BTreeMap;
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq)]
struct Rule {
    fixed: bool,
    size: bool,
    group: usize,
}
#[derive(Clone, PartialEq, Default)]
pub(super) struct Rules {
    map: BTreeMap<usize, Rule>,
    blocked: bool,
    deleted: bool,
}
impl Rules {
    pub(super) fn remap(&mut self, keys: &[Option<usize>]) {
        self.map = std::mem::take(&mut self.map)
            .into_iter()
            .filter_map(|(i, r)| Some((keys.get(i).copied().flatten()?, r)))
            .collect();
    }
    pub(super) fn store(&self, m: &mut Mask, order: &[usize]) {
        m.extra.remove("nativeConstraints");
        if self.map.is_empty() {
            return;
        }
        let mut q = self.clone();
        q.remap(&order.iter().copied().map(Some).collect::<Vec<_>>());
        m.extra
            .insert("nativeConstraints".into(), serde_json::json!(q.map));
    }
    pub(super) fn read(&mut self, m: &Mask, n: usize) {
        if let Some(value) = m.extra.get("nativeConstraints") {
            self.map = serde_json::from_value(value.clone()).unwrap_or_default();
            self.map.retain(|&k, r| k < n && r.group < usize::MAX);
        }
    }
}
impl ops::Repeat {
    pub(super) fn member(&self, i: usize, items: &[Item]) -> Item {
        let n = self.original.len();
        let mut copy = items[self.original[i % n]].clone();
        let k = 1 + i / n;
        copy.translate(vec2(
            (k % self.cols) as f32 * self.pitch[0] + ((k / self.cols) % 2) as f32 * self.offset,
            (k / self.cols) as f32 * self.pitch[1],
        ));
        copy
    }
}
impl Drawing {
    fn groups(&self) -> BTreeSet<usize> {
        self.selected
            .iter()
            .filter_map(|i| self.rules.map.get(i).map(|r| r.group).filter(|&g| g != 0))
            .collect()
    }
    pub(super) fn expand_groups(&mut self) {
        let groups = self.groups();
        self.selected.extend(
            self.rules
                .map
                .iter()
                .filter_map(|(&i, r)| groups.contains(&r.group).then_some(i)),
        );
    }
    pub(super) fn toggle_group(&mut self, i: usize) {
        if self.selected.insert(i) {
            self.expand_groups();
        } else {
            self.selected.remove(&i);
            if let Some(r) = self.rules.map.get(&i).filter(|r| r.group != 0) {
                self.selected
                    .retain(|k| self.rules.map.get(k).is_none_or(|a| a.group != r.group));
            }
        }
    }
    pub(super) fn permit_delete(&mut self) -> bool {
        let groups = self.groups();
        self.rules.blocked = self.rules.map.iter().any(|(i, r)| {
            if self.selected.contains(i) {
                r.fixed || r.size || r.group != 0
            } else {
                groups.contains(&r.group)
            }
        });
        self.rules.deleted = !self.rules.blocked;
        self.rules.deleted
    }
    pub(super) fn reconcile(&mut self, old: &Self) -> Result<(), String> {
        let msg = "잠금 또는 그룹을 먼저 해제하세요";
        if self.rules.blocked {
            return Err(msg.into());
        }
        if std::mem::take(&mut self.rules.deleted) {
            return Ok(());
        }
        for r in &mut self.repeats {
            if !old
                .repeats
                .iter()
                .any(|a| a.original == r.original && a.copies == r.copies)
            {
                continue;
            }
            for (i, &id) in r.copies.iter().enumerate() {
                let expected = r.member(i, &self.items);
                let source = r.original[i % r.original.len()];
                if !r.exceptions.contains(&i)
                    && old.items[source] != self.items[source]
                    && (old.items[id] == self.items[id] || !old.selected.contains(&id))
                {
                    self.items[id] = expected.clone();
                }
                if self.items[id] == expected {
                    r.exceptions.remove(&i);
                } else {
                    r.exceptions.insert(i);
                }
            }
        }
        let mut moves = BTreeMap::new();
        for (&i, r) in &old.rules.map {
            let (a, b) = (&old.items[i], &self.items[i]);
            if r.fixed && a != b {
                return Err(msg.into());
            }
            let delta = b.bounds().min - a.bounds().min;
            if r.size || r.group != 0 {
                let mut moved = a.clone();
                moved.translate(delta);
                if moved != *b {
                    return Err(msg.into());
                }
            }
            if r.group != 0 && moves.insert(r.group, delta).is_some_and(|d| d != delta) {
                return Err(msg.into());
            }
        }
        Ok(())
    }
    fn constrain(&mut self, action: u8) {
        let id = (1..=4097)
            .find(|id| !self.rules.map.values().any(|r| r.group == *id))
            .unwrap();
        for &i in &self.selected {
            let r = self.rules.map.entry(i).or_default();
            match action {
                0 => r.fixed = true,
                1 => r.size = true,
                2 => r.group = id,
                _ => *r = Rule::default(),
            }
        }
        self.rules.map.retain(|_, r| *r != Rule::default());
    }
}
#[derive(Default)]
pub(super) struct Panel {
    other: Option<usize>,
    margin: f32,
}
impl Editor {
    pub(super) fn cad_panel(&mut self, ui: &mut Ui, _: &Die) {
        if self.drawing.selected.is_empty() {
            return;
        }
        let locked = self
            .drawing
            .selected
            .iter()
            .filter(|i| self.drawing.rules.map.contains_key(i))
            .count();
        ui.horizontal_wrapped(|ui| {
            for (k, label) in ["고정", "CD 잠금", "그룹", "해제"].iter().enumerate() {
                if ui
                    .add_enabled(
                        match k {
                            2 => self.drawing.selected.len() > 1,
                            3 => locked > 0,
                            _ => true,
                        },
                        Button::new(*label),
                    )
                    .on_hover_text(
                        [
                            "이동·편집·삭제 방지",
                            "치수 유지 · 이동 가능",
                            "간격과 피치를 유지하며 함께 이동",
                            "선택한 도형의 잠금과 그룹 해제",
                        ][k],
                    )
                    .clicked()
                {
                    self.edit(|a| {
                        a.expand_groups();
                        a.constrain(k as u8);
                        Ok(())
                    });
                }
            }
        });
        if locked > 0 {
            ui.label(sub(format!("잠금·그룹 {}개", locked)).color(BLUE));
        }
    }
    pub(super) fn cross_panel(&mut self, ui: &mut Ui, d: &Die) {
        ui.collapsing("마스크 연산 · 감싸기", |ui| {
            ui.horizontal(|ui| {
                nm(ui, "여유 nm", &mut self.cad.margin, d.unit, 0., 50000.);
            });
            let amount = self.cad.margin;
            if ui
                .add_enabled(
                    !self.drawing.selected.is_empty() && amount > 0.,
                    Button::new("선택을 감싸는 도형 추가"),
                )
                .clicked()
            {
                self.edit(|a| {
                    a.insert(a.chosen(), d)?;
                    a.offset(d, amount)
                });
            }
            let other = &mut self.cad.other;
            if *other == Some(self.index) {
                *other = None;
            }
            ComboBox::from_id_salt("operand")
                .width(196.)
                .selected_text(
                    other
                        .and_then(|i| self.masks.get(i))
                        .map_or("참조 마스크", |m: &Mask| m.name.as_str()),
                )
                .show_ui(ui, |ui| {
                    for (i, m) in self.masks.iter().enumerate() {
                        if i != self.index {
                            ui.selectable_value(other, Some(i), &m.name);
                        }
                    }
                });
            let Some(i) = *other else { return };
            let reference = self
                .draft(i)
                .cloned()
                .unwrap_or_else(|| Drawing::read(&self.masks[i]));
            ui.label(sub("A 현재 마스크 전체 · B 참조 원본 유지"));
            ui.horizontal_wrapped(|ui| {
                for (k, label) in ["합집합", "A − B", "교집합", "B − A"].iter().enumerate()
                {
                    if ui.button(*label).clicked() {
                        self.edit(|a| {
                            if reference.items.is_empty() {
                                return Err("참조 마스크가 비었습니다".into());
                            }
                            a.selected = (0..a.items.len()).collect();
                            a.raster_sets(d, k as u8, false, 0., &reference.items)
                        });
                    }
                }
            });
            if ui.button("B를 감싸는 도형 추가").clicked() {
                self.edit(|a| {
                    a.insert(reference.items.clone(), d)?;
                    if amount > 0. {
                        a.offset(d, amount)?;
                    }
                    Ok(())
                });
            }
        });
    }
    pub(super) fn guides(&self, p: &Painter, map: Map, area: Rect, d: &Die) {
        if !self.options.align
            || !matches!(self.gesture, Some(Gesture::Move(..) | Gesture::Resize(..)))
        {
            return;
        }
        let Some(b) = self.drawing.bounds() else {
            return;
        };
        let green = Color32::from_rgb(0, 149, 119);
        for axis in 0..2 {
            let mut aligned = false;
            let mut gaps = [f32::INFINITY; 2];
            for (i, v) in self.drawing.items.iter().enumerate() {
                if self.drawing.selected.contains(&i) {
                    continue;
                }
                let r = v.bounds();
                for a in [b.min, b.center(), b.max] {
                    if !aligned
                        && [r.min, r.center(), r.max]
                            .iter()
                            .any(|v| (v[axis] - a[axis]).abs() < 0.001)
                    {
                        let q = map.screen(a);
                        let mut l = area.min;
                        let mut h = area.max;
                        l[axis] = q[axis];
                        h[axis] = q[axis];
                        line(p, l, h, green);
                        aligned = true;
                    }
                }
                if r.max[1 - axis] > b.min[1 - axis] && r.min[1 - axis] < b.max[1 - axis] {
                    for (k, g) in [b.min[axis] - r.max[axis], r.min[axis] - b.max[axis]]
                        .into_iter()
                        .enumerate()
                    {
                        if g >= 0. {
                            gaps[k] = gaps[k].min(g)
                        }
                    }
                }
            }
            if gaps[0].is_finite() && (gaps[0] - gaps[1]).abs() < 0.001 {
                for side in [-1., 1.] {
                    let mut pt = b.center();
                    pt[axis] += side * b.size()[axis] * 0.5;
                    let mut end = pt;
                    end[axis] += side * gaps[0];
                    line(p, map.screen(pt), map.screen(end), green);
                }
                txt(
                    p,
                    area.left_bottom() + vec2(10., -12. - axis as f32 * 19.),
                    Align2::LEFT_BOTTOM,
                    format!("{} 동일 간격 {:.1} nm", ["X", "Y"][axis], gaps[0] * d.unit),
                    12.,
                    true,
                    green,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_edits_keep_exceptions_and_locks() {
        let d = example(0).die;
        let mut a = Drawing::default();
        a.insert(vec![Item::Circle(pos2(20., 20.), 4.)], &d)
            .unwrap();
        a.array(3, 1, vec2(20., 20.), &d).unwrap();
        a.selected = [2].into();
        let old = a.clone();
        a.items[2].translate(vec2(1., 0.));
        a.reconcile(&old).unwrap();
        assert_eq!(a.repeats[0].exceptions.len(), 1);
        a.selected = [0].into();
        let old = a.clone();
        a.items[0] = Item::Circle(pos2(20., 20.), 6.);
        a.reconcile(&old).unwrap();
        assert_eq!(a.items[1].bounds().width(), 12.);
        assert_eq!(a.items[2].bounds().width(), 8.);
        a.constrain(0);
        let mut m = Mask::default();
        a.write(&mut m);
        let mut saved = Drawing::read(&m);
        assert_eq!(saved.repeats[0].exceptions.len(), 1);
        let before = saved.clone();
        saved.items[0].translate(vec2(1., 0.));
        assert!(saved.reconcile(&before).is_err());
    }
    #[test]
    fn cross_mask_unions_and_rigid_group() {
        let d = example(0).die;
        let rect = |x| Item::Box(Rect::from_min_size(pos2(x, 5.), vec2(10., 10.)));
        let mut a = Drawing::default();
        a.insert(vec![rect(0.), rect(5.)], &d).unwrap();
        for (k, area) in [220., 70., 80., 70.].into_iter().enumerate() {
            let mut q = a.clone();
            q.raster_sets(&d, k as u8, false, 0., &[rect(7.), rect(12.)])
                .unwrap();
            assert_eq!(q.items.iter().map(|a| a.bounds().area()).sum::<f32>(), area);
        }
        a.constrain(2);
        let mut b = a.clone();
        b.move_by(vec2(2., 3.), &d);
        b.reconcile(&a).unwrap();
        b.items[1].translate(vec2(2., 0.));
        assert!(b.reconcile(&a).is_err());
    }
}
