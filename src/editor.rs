use super::*;
#[path = "cad.rs"]
mod cad;
#[path = "layout_tools.rs"]
mod layout_tools;
#[path = "mask_ops.rs"]
mod ops;
use crate::outline::Outline;
use std::collections::BTreeSet;

pub(super) enum Outcome {
    Editing,
    Cancel,
    Apply(Box<Project>, Option<(usize, [usize; 2])>),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Box,
    Circle,
    Oval,
    Polygon,
    Wire,
    Pan,
}
#[derive(Clone, PartialEq)]
enum Item {
    Box(Rect),
    Circle(Pos2, f32),
    Path(Outline),
}
impl Item {
    fn bounds(&self) -> Rect {
        match self {
            Self::Box(r) => *r,
            Self::Circle(c, r) => Rect::from_center_size(*c, Vec2::splat(2. * r)),
            Self::Path(p) => {
                let [x, y, a, b] = p.bounds();
                Rect::from_min_max(pos2(x, y), pos2(a, b))
            }
        }
    }
    fn hit(&self, q: Pos2, tol: f32) -> bool {
        if !self.bounds().expand(tol).contains(q) {
            return false;
        }
        match self {
            Self::Box(_) => true,
            Self::Circle(c, r) => c.distance(q) <= r + tol,
            Self::Path(path) => {
                let mut spans = Vec::new();
                path.spans(q.y, tol, &mut spans);
                spans.iter().any(|&(l, r)| q.x >= l && q.x <= r)
            }
        }
    }
    fn map(&mut self, f: impl Fn(Pos2) -> Pos2) {
        match self {
            Self::Box(r) => *r = Rect::from_two_pos(f(r.min).round(), f(r.max).round()),
            Self::Circle(c, _) => *c = f(*c),
            Self::Path(p) => {
                for a in &mut p.points {
                    *a = f(Pos2::from(*a)).into();
                }
            }
        }
    }
    fn translate(&mut self, d: Vec2) {
        self.map(|p| p + d)
    }
    fn valid(&self, d: &Die) -> bool {
        let r = self.bounds();
        if !r.is_positive() {
            return false;
        }
        if d.auto {
            return edit_bounds(d).contains_rect(r) && !matches!(self,Self::Path(p) if !p.valid());
        }
        match self {
            Self::Path(p) => {
                p.valid()
                    && p.points
                        .iter()
                        .all(|&[x, y]| x >= 0. && y >= 0. && x <= d.w as f32 && y <= d.d as f32)
            }
            _ => die_rect(d).contains_rect(r),
        }
    }
    fn resized(&self, r: Rect) -> Self {
        match self {
            Self::Box(_) => Self::Box(Rect::from_min_max(r.min.round(), r.max.round())),
            Self::Circle(..) => Self::Circle(r.center(), r.width().min(r.height()) / 2.),
            Self::Path(path) => {
                let src = self.bounds().shrink(path.width / 2.);
                let dst = r.shrink(path.width / 2.);
                if dst.width() < 0. || dst.height() < 0. {
                    return self.clone();
                }
                let mut copy = self.clone();
                copy.map(|q| {
                    dst.min + (q - src.min) / src.size().max(Vec2::splat(0.00001)) * dst.size()
                });
                copy
            }
        }
    }
}
fn edit_bounds(d: &Die) -> Rect {
    if d.auto {
        Rect::from_min_max(pos2(-500000., -500000.), pos2(500000., 500000.))
    } else {
        die_rect(d)
    }
}
fn die_rect(d: &Die) -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(d.w as f32, d.d as f32))
}
#[derive(Default, Clone, PartialEq)]
struct Drawing {
    cells: Vec<crate::gds::Instance>,
    rules: cad::Rules,
    repeats: Vec<ops::Repeat>,
    items: Vec<Item>,
    selected: BTreeSet<usize>,
}
impl Drawing {
    fn read(m: &Mask) -> Self {
        let mut a = Self::default();
        a.items.extend(m.rects.iter().map(|&[x, y, u, v]| {
            Item::Box(Rect::from_min_max(
                pos2(x as f32, y as f32),
                pos2(u as f32, v as f32),
            ))
        }));
        a.items.extend(
            m.circles
                .iter()
                .map(|&[x, y, r]| Item::Circle(pos2(x, y), r)),
        );
        a.items.extend(m.paths.iter().cloned().map(Item::Path));
        if let Some(raw) = m.extra.get("nativeCells") {
            if let Ok(cells) = serde_json::from_value::<Vec<crate::gds::Instance>>(raw.clone()) {
                let mut used = BTreeSet::new();
                if cells.iter().all(|c| {
                    !c.ids.is_empty() && c.ids.iter().all(|&i| i < m.rects.len() && used.insert(i))
                }) {
                    a.cells = cells;
                }
            }
        }
        a.read_array(m);
        a
    }
    fn write(&self, m: &mut Mask) {
        m.rects.clear();
        m.circles.clear();
        m.paths.clear();
        for shape in &self.items {
            match shape {
                Item::Box(r) => m.rects.push([
                    r.min.x as usize,
                    r.min.y as usize,
                    r.max.x as usize,
                    r.max.y as usize,
                ]),
                Item::Circle(c, r) => m.circles.push([c.x, c.y, *r]),
                Item::Path(p) => m.paths.push(p.clone()),
            }
        }
        self.store_array(m);
    }
    fn bounds(&self) -> Option<Rect> {
        self.selected
            .iter()
            .map(|&i| self.items[i].bounds())
            .reduce(|a, b| a.union(b))
    }
    fn chosen(&self) -> Vec<Item> {
        self.selected
            .iter()
            .map(|&i| self.items[i].clone())
            .collect()
    }
    fn move_by(&mut self, delta: Vec2, d: &Die) {
        if let Some(r) = self.bounds() {
            let delta = delta.round().clamp(
                (edit_bounds(d).min - r.min).ceil().min(Vec2::ZERO),
                (edit_bounds(d).max - r.max).floor().max(Vec2::ZERO),
            );
            for &i in &self.selected {
                self.items[i].translate(delta)
            }
        }
    }
    fn delete(&mut self) {
        if !self.permit_delete() {
            return;
        }
        self.remap_arrays();
        for &i in self.selected.iter().rev() {
            self.items.remove(i);
        }
        self.selected.clear()
    }
    fn insert(&mut self, items: Vec<Item>, d: &Die) -> Result<(), String> {
        if items.is_empty() {
            return Err("먼저 도형을 선택하세요".into());
        }
        if self.items.len() + items.len() > 4096 {
            return Err("한 마스크에 도형을 4,096개까지 넣을 수 있습니다".into());
        }
        if items.iter().any(|s| !s.valid(d)) {
            return Err("도형이 경계를 벗어나거나 크기가 너무 작습니다".into());
        }
        let nodes: usize = self
            .items
            .iter()
            .chain(&items)
            .map(|s| {
                if let Item::Path(p) = s {
                    p.points.len()
                } else {
                    0
                }
            })
            .sum();
        if nodes > 65536 {
            return Err("한 마스크에 꼭짓점이 너무 많습니다".into());
        }
        self.selected = (self.items.len()..self.items.len() + items.len()).collect();
        self.items.extend(items);
        Ok(())
    }
    #[cfg(test)]
    fn array(&mut self, cols: usize, rows: usize, pitch: Vec2, d: &Die) -> Result<(), String> {
        self.array_shifted(cols, rows, pitch, 0., d)
    }
    fn array_shifted(
        &mut self,
        cols: usize,
        rows: usize,
        pitch: Vec2,
        offset: f32,
        d: &Die,
    ) -> Result<(), String> {
        if cols * rows <= 1 || (cols > 1 && pitch.x == 0.) || (rows > 1 && pitch.y == 0.) {
            return Err("개수와 피치를 확인하세요".into());
        }
        let total = (cols * rows - 1) * self.selected.len();
        if total + self.items.len() > 4096 {
            return Err("배열이 4,096개 도형을 초과합니다".into());
        }
        let mut copies = Vec::with_capacity(total);
        let original = self.selected.clone();
        for y in 0..rows {
            for x in 0..cols {
                if x == 0 && y == 0 {
                    continue;
                }
                let delta = vec2(x as f32, y as f32) * pitch + vec2((y % 2) as f32 * offset, 0.);
                for &i in &original {
                    let mut a = self.items[i].clone();
                    a.translate(delta);
                    copies.push(a);
                }
            }
        }
        self.insert(copies, d)?;
        self.record(&original, cols, rows, pitch, offset);
        self.selected.extend(original);
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Map {
    zero: Pos2,
    scale: f32,
}
impl Map {
    fn screen(self, a: Pos2) -> Pos2 {
        self.zero + vec2(a.x, -a.y) * self.scale
    }
    fn model(self, p: Pos2) -> Pos2 {
        let q = (p - self.zero) / self.scale;
        pos2(q.x, -q.y)
    }
    fn rect(self, r: Rect) -> Rect {
        Rect::from_two_pos(self.screen(r.min), self.screen(r.max))
    }
}
enum Gesture {
    Move(Pos2, Drawing),
    Resize(Pos2, usize, Drawing),
    Vertex(usize, usize, Drawing),
    Draw(Pos2),
    Marquee(Pos2, bool),
}
pub(super) struct Editor {
    expanded: bool,
    cad: cad::Panel,
    full: Option<layout_tools::Full>,
    tools: layout_tools::LayoutTools,
    options: ops::Options,
    auto: bool,
    frame: Option<Rect>,
    masks: Vec<Mask>,
    index: usize,
    drawing: Drawing,
    undo: Vec<Drawing>,
    redo: Vec<Drawing>,
    clipboard: Vec<Item>,
    gesture: Option<Gesture>,
    tool: Tool,
    vertices: Vec<Pos2>,
    pitch: Vec2,
    array_name: String,
    cols: usize,
    rows: usize,
    wire: f32,
    zoom: f32,
    pan: Vec2,
    grid: bool,
    snap: usize,
    ghost: Option<usize>,
    error: String,
    discard: bool,
    preview: bool,
    live: live::Preview,
    nodes: bool,
    numeric: Option<Drawing>,
}
impl Editor {
    pub(super) fn new(p: &Project, i: usize) -> Self {
        let mut masks = p.masks.clone();
        let mut error = String::new();
        if i >= masks.len() {
            if masks.len() < 320 {
                masks.push(Mask {
                    name: format!("Mask {}", masks.len() + 1),
                    ..Default::default()
                });
            } else {
                error = "마스크는 최대 320개입니다".into();
            }
        }
        let index = i.min(masks.len() - 1);
        let drawing = Drawing::read(&masks[index]);
        let tool = if drawing.items.is_empty() {
            Tool::Box
        } else {
            Tool::Select
        };
        let layout = p.die.layout();
        let pitch = vec2((layout.w / 6).max(1) as f32, (layout.d / 5).max(1) as f32);
        Self {
            full: None,
            expanded: false,
            cad: Default::default(),
            tools: layout_tools::LayoutTools::new(layout.unit),
            options: Default::default(),
            auto: p.die.auto,
            frame: None,
            masks,
            index,
            drawing,
            undo: vec![],
            redo: vec![],
            clipboard: vec![],
            gesture: None,
            tool,
            vertices: vec![],
            pitch,
            array_name: String::new(),
            cols: 3,
            rows: 2,
            wire: (layout.w.min(layout.d) / 24).max(1) as f32,
            zoom: 1.,
            pan: Vec2::ZERO,
            grid: true,
            snap: 1,
            ghost: None,
            error,
            discard: false,
            preview: false,
            live: Default::default(),
            nodes: false,
            numeric: None,
        }
    }
    fn draft(&self, i: usize) -> Option<&Drawing> {
        if i == self.index {
            Some(&self.drawing)
        } else {
            self.options.saved.get(&i).map(|s| &s.0)
        }
    }
    fn extent(&self, d: &Die) -> Rect {
        let mut area = die_rect(d);
        for i in 0..self.masks.len() {
            if let Some(draft) = self.draft(i) {
                for item in &draft.items {
                    area = area.union(item.bounds());
                }
            }
        }
        area
    }
    fn padding(&self, p: &Project) -> [usize; 4] {
        let d = p.die.layout();
        let r = self.extent(&d);
        let [sx, sy] = p.die.strides();
        let cells = |v: f32, n: usize| ((v - 0.00001).ceil() as usize).div_ceil(n);
        [
            cells(-r.min.x, sx),
            cells(-r.min.y, sy),
            cells(r.max.x - d.w as f32, sx),
            cells(r.max.y - d.d as f32, sy),
        ]
    }
    fn proposed(&self, d: &Die) -> Result<Drawing, String> {
        let mut a = self.drawing.clone();
        a.array_shifted(self.cols, self.rows, self.pitch, self.tools.offset, d)?;
        a.name_last(&self.array_name);
        Ok(a)
    }
    fn apply_draft(&mut self, p: &Project, step: usize) -> Result<Project, String> {
        if p.steps[step].follows() && self.drawing.items.is_empty() {
            return Err(
                "하부 재료 영역을 가져오거나 도형을 그린 후 고정 마스크로 전환하세요".into(),
            );
        }
        self.commit(p, step)
    }
    fn commit(&mut self, p: &Project, step: usize) -> Result<Project, String> {
        if self.preview {
            let mut d = p.die.layout();
            d.auto = self.auto;
            let a = self.proposed(&d)?;
            let original = std::mem::replace(&mut self.drawing, a);
            let result = self.committed(p, step);
            self.drawing = original;
            result
        } else {
            self.committed(p, step)
        }
    }
    fn committed(&self, p: &Project, step: usize) -> Result<Project, String> {
        let mut next = p.clone();
        next.set_auto(self.auto);
        let padding = if self.auto { self.padding(p) } else { [0; 4] };
        let [sx, sy] = p.die.strides();
        let offset = vec2((padding[0] * sx) as f32, (padding[1] * sy) as f32);
        let expanded = next.die.expanded(padding)?;
        super::review::move_bookmarks(&mut next, &expanded);
        next.die = expanded;
        next.masks = self.masks.clone();
        for (i, m) in next.masks.iter_mut().enumerate() {
            if let Some(draw) = self.draft(i) {
                let mut draw = draw.clone();
                for item in &mut draw.items {
                    if !self.auto && matches!(item,Item::Box(r) if r.min.x<0. ||r.min.y<0.) {
                        return Err("도면 밖의 사각형이 있습니다. 자동 확장을 켜세요".into());
                    }
                    item.translate(offset);
                }
                draw.write(m);
            } else {
                m.shift([offset.x as usize, offset.y as usize]);
            }
        }
        if let Some(s) = &self.tools.process {
            next.steps[step] = s.clone();
        }
        next.steps[step].detach_surface();
        next.steps[step].mask = self.index as i32;
        next.validate()?;
        Ok(next)
    }
    fn through_selection(&self, old: &Die, next: &Die) -> Option<[usize; 2]> {
        let center = self.drawing.bounds()?.center();
        let strides = old.strides();
        Some(std::array::from_fn(|k| {
            let padding =
                (old.origin[k] - next.origin[k]) as f32 / crate::grid::ticks(old.unit) as f32;
            (((center[k] + padding) / strides[k] as f32).floor() as usize)
                .min([next.w, next.d][k] - 1)
        }))
    }
    pub(super) fn copy_mask(&mut self) {
        if self.masks.len() >= 320 {
            return;
        }
        let mut m = self.masks[self.index].clone();
        m.extra.remove("nativeLocked");
        let copy = self.drawing.clone();
        let base = format!("{} 사본", m.name);
        m.name = base.clone();
        let mut n = 2;
        while self.masks.iter().any(|other| other.name == m.name) {
            m.name = format!("{base} {n}");
            n += 1;
        }
        self.masks.push(m);
        self.switch(self.masks.len() - 1);
        self.drawing = copy;
    }
    fn switch(&mut self, i: usize) {
        self.options.saved.insert(
            self.index,
            (
                std::mem::take(&mut self.drawing),
                std::mem::take(&mut self.undo),
                std::mem::take(&mut self.redo),
            ),
        );
        self.index = i;
        self.preview = false;
        self.tools.last = None;
        self.array_name.clear();
        (self.drawing, self.undo, self.redo) = self
            .options
            .saved
            .remove(&i)
            .unwrap_or_else(|| (Drawing::read(&self.masks[i]), vec![], vec![]));
        self.tool = if self.drawing.items.is_empty() {
            Tool::Box
        } else {
            Tool::Select
        };
        if self.ghost == Some(i) {
            self.ghost = None;
        }

        self.vertices.clear();
        self.gesture = None;
        self.numeric = None;
        self.error.clear();
    }
    fn remember(&mut self, before: Drawing) {
        if let Err(e) = self.drawing.reconcile(&before) {
            self.drawing = before;
            self.error = e;
            return;
        }
        if before.cells != self.drawing.cells
            || before.items != self.drawing.items
            || before.repeats != self.drawing.repeats
            || before.rules != self.drawing.rules
        {
            if self.undo.len() >= 48 {
                self.undo.remove(0);
            }
            self.undo.push(before);
            self.redo.clear();
            self.error.clear();
        }
    }
    fn edit(&mut self, f: impl FnOnce(&mut Drawing) -> Result<(), String>) {
        let old = self.drawing.clone();
        match f(&mut self.drawing) {
            Ok(()) => self.remember(old),
            Err(e) => {
                self.drawing = old;
                self.error = e;
            }
        }
    }
    fn history(&mut self, redo: bool) {
        if !redo && self.vertices.pop().is_some() {
            return;
        }
        let (a, b) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(d) = a.pop() {
            b.push(std::mem::replace(&mut self.drawing, d));
            self.preview = false;
            self.error.clear();
        }
    }
    fn fit(&mut self) {
        self.zoom = 1.;
        self.pan = Vec2::ZERO
    }
    fn finish_path(&mut self, d: &Die) {
        let wire = self.tool == Tool::Wire;
        if self.vertices.len() < if wire { 2 } else { 3 } {
            self.error = "꼭짓점을 더 찍어 주세요".into();
            return;
        }
        let p = Outline {
            width: if wire { self.wire } else { 0. },
            points: self.vertices.iter().map(|q| q.into()).collect(),
        };
        self.edit(|a| a.insert(vec![Item::Path(p)], d));
        if self.error.is_empty() {
            self.vertices.clear();
        }
    }
    fn paste(&mut self, mut shapes: Vec<Item>, d: &Die) {
        let Some(r) = shapes.iter().map(Item::bounds).reduce(Rect::union) else {
            return;
        };
        let shift = (d.w.min(d.d) / 24).clamp(1, 12) as f32;
        let mut delta = Vec2::ZERO;
        for k in 0..2 {
            let room = (edit_bounds(d).max[k] - r.max[k]).floor();
            delta[k] = if room >= shift {
                shift
            } else if r.min[k] >= shift {
                -shift
            } else if room >= 1. {
                room
            } else {
                -r.min[k].floor()
            };
        }
        if delta == Vec2::ZERO {
            self.error = "복제할 여백이 없습니다".into();
            return;
        }
        for s in &mut shapes {
            s.translate(delta)
        }
        self.edit(|a| a.insert(shapes, d));
        self.tool = Tool::Select;
    }
    fn transform(&mut self, d: &Die, action: usize) {
        let Some(r) = self.drawing.bounds() else {
            return;
        };
        let c = r.center();
        self.edit(|a| {
            for &i in &a.selected {
                let shape = &mut a.items[i];
                match action {
                    0 => shape.map(|p| pos2(2. * c.x - p.x, p.y)),
                    1 => shape.map(|p| pos2(p.x, 2. * c.y - p.y)),
                    2 => shape.map(|p| c + vec2(c.y - p.y, p.x - c.x)),
                    k => {
                        let b = shape.bounds();
                        let axis = usize::from(k >= 6);
                        let mut v = Vec2::ZERO;
                        v[axis] = match (k - 3) % 3 {
                            0 => r.min[axis] - b.min[axis],
                            1 => c[axis] - b.center()[axis],
                            _ => r.max[axis] - b.max[axis],
                        };
                        shape.translate(v.round());
                    }
                }
                if !shape.valid(d) {
                    return Err("변환 결과가 도면을 벗어납니다".into());
                }
            }
            Ok(())
        });
    }
}
fn paint_path(p: &Painter, path: &Outline, map: Map, fill: Color32, stroke: Stroke) {
    let points: Vec<_> = path.points.iter().map(|&q| map.screen(q.into())).collect();
    if path.width > 0. {
        let w = (path.width * map.scale).max(1.);
        for pair in points.windows(2) {
            p.line_segment([pair[0], pair[1]], Stroke::new(w, fill));
        }
        for &q in &points {
            p.circle_filled(q, w * 0.5, fill);
        }
        if stroke.width > 0. {
            p.add(Shape::line(points, stroke));
        }
    } else {
        // Split at vertex heights, then draw even-odd trapezoids so that
        // concave masks have the same fill as their scan conversion.
        let mut levels: Vec<_> = points.iter().map(|q| q.y).collect();
        levels.sort_unstable_by(f32::total_cmp);
        levels.dedup();
        let mut edges = Vec::new();
        let mut mesh = egui::Mesh::default();
        for ys in levels.windows(2) {
            let (a, b) = (ys[0], ys[1]);
            edges.clear();
            for i in 0..points.len() {
                let (q, r) = (points[i], points[(i + 1) % points.len()]);
                if q.y.min(r.y) > a || q.y.max(r.y) < b {
                    continue;
                }
                let x = |y: f32| q.x + (y - q.y) * (r.x - q.x) / (r.y - q.y);
                edges.push((x(a), x(b)));
            }
            edges.sort_unstable_by(|x, y| (x.0 + x.1).total_cmp(&(y.0 + y.1)));
            for pair in edges.chunks_exact(2) {
                let (l, r) = (pair[0], pair[1]);
                let i = mesh.vertices.len() as u32;
                for q in [pos2(l.0, a), pos2(r.0, a), pos2(r.1, b), pos2(l.1, b)] {
                    mesh.colored_vertex(q, fill);
                }
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
        }
        p.add(Shape::mesh(mesh));
        if stroke.width > 0. {
            p.add(Shape::closed_line(points, stroke));
        }
    }
}
pub(super) fn preview_paths(p: &Painter, m: &Mask, r: Rect, scale: f32) {
    for path in &m.paths {
        paint_path(
            p,
            path,
            Map {
                zero: r.left_bottom(),
                scale,
            },
            BLUE,
            Stroke::NONE,
        )
    }
}
fn paint_item(p: &Painter, item: &Item, map: Map, selected: bool, ghost: bool) {
    let r = map.rect(item.bounds());
    if !p.clip_rect().intersects(r) {
        return;
    }
    let (fill, edge) = if ghost {
        (
            Color32::from_rgb(219, 225, 237),
            Color32::from_rgb(166, 177, 199),
        )
    } else if selected {
        (Color32::from_rgb(118, 202, 255), BLUE)
    } else {
        (
            Color32::from_rgb(67, 139, 244),
            Color32::from_rgb(29, 108, 220),
        )
    };
    paint_tinted(
        p,
        item,
        map,
        selected,
        fill.gamma_multiply(if ghost { 0.7 } else { 0.83 }),
        edge,
    );
}
fn paint_tinted(p: &Painter, item: &Item, map: Map, selected: bool, fill: Color32, edge: Color32) {
    let r = map.rect(item.bounds());
    if !p.clip_rect().intersects(r) {
        return;
    }
    let stroke = Stroke::new(if selected { 1.7 } else { 0.8 }, edge);
    match item {
        Item::Box(_) => {
            p.rect(r, 0, fill, stroke, StrokeKind::Inside);
        }
        Item::Circle(c, r) => {
            p.circle(map.screen(*c), r * map.scale, fill, stroke);
        }
        Item::Path(path) => paint_path(p, path, map, fill, stroke),
    }
}
fn corners(r: Rect) -> [Pos2; 4] {
    [r.min, r.right_top(), r.max, r.left_bottom()]
}
fn make(tool: Tool, a: Pos2, b: Pos2, d: &Die) -> Option<Item> {
    let r = Rect::from_two_pos(a, b);
    if tool == Tool::Circle {
        let rad = if d.auto {
            (b - a).length().round()
        } else {
            (b - a)
                .length()
                .round()
                .min(a.x.min(a.y).min(d.w as f32 - a.x).min(d.d as f32 - a.y))
        };
        return (rad > 0.).then_some(Item::Circle(a, rad));
    }
    if !r.is_positive() {
        return None;
    }
    if tool == Tool::Oval {
        let points = (0..48)
            .map(|i| {
                let (s, c) = (i as f32 * std::f32::consts::TAU / 48.).sin_cos();
                (r.center() + vec2(c, s) * r.size() * 0.5).into()
            })
            .collect();
        Some(Item::Path(Outline { points, width: 0. }))
    } else {
        Some(Item::Box(r))
    }
}

impl Editor {
    fn start_drag(&mut self, raw: Pos2, snap: Pos2, scale: f32, shift: bool) {
        match self.tool {
            Tool::Select => {
                if let Some(r) = self
                    .drawing
                    .bounds()
                    .filter(|_| self.drawing.selected.len() == 1)
                {
                    let i = *self.drawing.selected.first().unwrap();
                    if self.nodes {
                        if let Item::Path(path) = &self.drawing.items[i] {
                            if let Some(k) = path
                                .points
                                .iter()
                                .position(|q| Pos2::from(*q).distance(raw) * scale <= 7.)
                            {
                                self.gesture = Some(Gesture::Vertex(i, k, self.drawing.clone()));
                                return;
                            }
                        }
                    }
                    if let Some(k) = corners(r)
                        .iter()
                        .position(|q| q.distance(raw) * scale <= 6.)
                    {
                        self.gesture = Some(Gesture::Resize(
                            corners(r)[(k + 2) % 4],
                            i,
                            self.drawing.clone(),
                        ));
                        return;
                    }
                }
                if let Some(i) = self
                    .drawing
                    .items
                    .iter()
                    .rposition(|q| q.hit(raw, 2. / scale))
                {
                    if !self.drawing.selected.contains(&i) {
                        if !shift {
                            self.drawing.selected.clear();
                        }
                        self.drawing.selected.insert(i);
                    }
                    self.drawing.expand_groups();
                    self.gesture = Some(Gesture::Move(snap, self.drawing.clone()));
                } else {
                    self.gesture = Some(Gesture::Marquee(snap, shift));
                }
            }
            Tool::Box | Tool::Oval | Tool::Circle => self.gesture = Some(Gesture::Draw(snap)),
            _ => (),
        }
    }
    fn click(&mut self, raw: Pos2, q: Pos2, scale: f32, shift: bool, double: bool, d: &Die) {
        self.error.clear();
        match self.tool {
            Tool::Select => {
                let hit = self
                    .drawing
                    .items
                    .iter()
                    .rposition(|a| a.hit(raw, 2. / scale));
                if !shift {
                    self.drawing.selected.clear()
                }
                if let Some(i) = hit {
                    self.drawing.toggle_group(i);
                }
            }
            Tool::Polygon | Tool::Wire => {
                let closing = self.tool == Tool::Polygon
                    && self.vertices.len() >= 3
                    && self.vertices[0].distance(q) * scale < 7.;
                let end = double
                    && self
                        .vertices
                        .last()
                        .is_some_and(|v| v.distance(q) * scale <= 5.);
                if !closing && !end && self.vertices.last() != Some(&q) && self.vertices.len() < 512
                {
                    self.vertices.push(q);
                }
                if closing || end {
                    self.finish_path(d)
                }
            }
            _ => {
                if let Some(item) = self.stamp(q, d) {
                    self.edit(|a| a.insert(vec![item], d));
                }
            }
        }
    }
    fn gesture(&mut self, q: Pos2, stop: bool, d: &Die) -> Option<Rect> {
        let mut marquee = None;
        if let Some(action) = self.gesture.take() {
            match &action {
                Gesture::Move(a, before) => {
                    self.drawing = before.clone();
                    if self.tools.clone_drag {
                        if let Err(e) = self.drawing.insert(before.chosen(), d) {
                            self.error = e;
                            return None;
                        }
                    }
                    self.drawing.move_by(q - *a, d);
                    if stop {
                        self.remember(before.clone());
                    } else if let Err(e) = self.drawing.reconcile(before) {
                        self.drawing = before.clone();
                        self.error = e;
                    }
                }
                Gesture::Vertex(i, k, before) => {
                    if let Item::Path(path) = &mut self.drawing.items[*i] {
                        let old = path.points[*k];
                        path.points[*k] = q.into();
                        if !path.valid() {
                            path.points[*k] = old;
                        }
                    }
                    if stop {
                        self.remember(before.clone());
                    } else if let Err(e) = self.drawing.reconcile(before) {
                        self.drawing = before.clone();
                        self.error = e;
                    }
                }
                Gesture::Resize(a, i, before) => {
                    let r = Rect::from_two_pos(*a, q);
                    let s = before.items[*i].resized(r);
                    if s.valid(d) {
                        self.drawing.items[*i] = s;
                    }
                    if stop {
                        self.remember(before.clone());
                    } else if let Err(e) = self.drawing.reconcile(before) {
                        self.drawing = before.clone();
                        self.error = e;
                    }
                }
                Gesture::Marquee(a, add) => {
                    let r = Rect::from_two_pos(*a, q);
                    marquee = Some(r);
                    if stop {
                        if !add {
                            self.drawing.selected.clear();
                        }
                        for (i, item) in self.drawing.items.iter().enumerate() {
                            if r.contains_rect(item.bounds()) {
                                self.drawing.selected.insert(i);
                            }
                        }
                    }
                }
                Gesture::Draw(a) => {
                    if stop {
                        if let Some(item) = make(self.tool, *a, q, d) {
                            self.edit(|v| v.insert(vec![item], d));
                        }
                    }
                }
            }
            if !stop {
                self.gesture = Some(action)
            }
        }
        marquee
    }
    fn cancel_drag(&mut self) {
        if let Some(
            Gesture::Move(_, old) | Gesture::Resize(_, _, old) | Gesture::Vertex(_, _, old),
        ) = self.gesture.take()
        {
            self.drawing = old
        }
    }
    fn dimension_lines(&self, p: &Painter, map: Map, r: Rect) {
        let ruler = |a: Pos2, b: Pos2, c: Color32| {
            let dir = (b - a).normalized();
            let tick = dir.rot90() * 4.;
            line(p, a, b, c);
            for q in [a, b] {
                line(p, q - tick, q + tick, c);
            }
        };
        ruler(
            r.left_bottom() + vec2(0., 9.),
            r.right_bottom() + vec2(0., 9.),
            BLUE,
        );
        ruler(
            r.right_top() + vec2(9., 0.),
            r.right_bottom() + vec2(9., 0.),
            BLUE,
        );
        if self.drawing.selected.len() == 2 {
            let mut selected = self
                .drawing
                .selected
                .iter()
                .map(|&i| &self.drawing.items[i]);
            let a = selected.next().unwrap();
            let b = selected.next().unwrap();
            let edge = |shape: &Item, other: &Item| {
                let center = shape.bounds().center();
                match shape {
                    Item::Circle(_, radius) => {
                        center + (other.bounds().clamp(center) - center).normalized() * *radius
                    }
                    _ => shape.bounds().clamp(other.bounds().clamp(center)),
                }
            };
            if !matches!(a, Item::Path(_)) && !matches!(b, Item::Path(_)) && ops::gap(a, b) > 0. {
                let mut u = edge(a, b);
                let mut v = edge(b, a);
                if matches!((a, b), (Item::Circle(..), Item::Circle(..))) {
                    let dir = (b.bounds().center() - a.bounds().center()).normalized();
                    u = a.bounds().center() + dir * a.bounds().width() * 0.5;
                    v = b.bounds().center() - dir * b.bounds().width() * 0.5;
                }
                if matches!((a, b), (Item::Box(_), Item::Box(_))) {
                    let overlap = a.bounds().intersect(b.bounds());
                    for k in 0..2 {
                        if overlap.max[k] >= overlap.min[k] {
                            u[k] = overlap.center()[k];
                            v[k] = u[k];
                        }
                    }
                }
                ruler(map.screen(u), map.screen(v), WARN);
            }
        }
    }
    fn float_size(&mut self, ui: &mut Ui, area: Rect, r: Rect, d: &Die) {
        let i = *self.drawing.selected.first().unwrap();
        let item = &self.drawing.items[i];
        let circle = matches!(item, Item::Circle(..));
        if matches!(item, Item::Path(_)) {
            return;
        }
        let b = item.bounds();
        let mut sz = b.size();
        let size = vec2(if circle { 114. } else { 204. }, 36.);
        let center = area.shrink2(size * 0.5 + vec2(8., 32.)).clamp(pos2(
            r.center().x,
            if r.bottom() + 88. < area.bottom() {
                r.bottom() + 42.
            } else {
                r.top() - 68.
            },
        ));
        let bar = Rect::from_center_size(center, size);
        ui.painter()
            .rect(bar, 9, WHITE, Stroke::new(1., LINE), StrokeKind::Inside);
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(("floating-size", i))
                .max_rect(bar.shrink2(vec2(9., 0.)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let mut change = nm(
                    ui,
                    if circle { "지름" } else { "폭" },
                    &mut sz.x,
                    d.unit,
                    1.,
                    edit_bounds(d).width(),
                );
                if !circle {
                    change |= nm(ui, "높이", &mut sz.y, d.unit, 1., edit_bounds(d).height());
                }
                ui.label(sub("nm"));
                if change {
                    self.edit(|a| {
                        let next = if circle {
                            Item::Circle(b.center(), sz.x / 2.)
                        } else {
                            Item::Box(Rect::from_center_size(b.center(), sz))
                        };
                        if !next.valid(d) {
                            return Err("도면 범위를 확인하세요".into());
                        }
                        a.items[i] = next;
                        Ok(())
                    })
                }
            },
        );
    }
    fn canvas(&mut self, ui: &mut Ui, area: Rect, d: &Die) -> Option<Item> {
        let resp = ui.interact(
            area,
            ui.id().with("mask-working-area"),
            Sense::click_and_drag(),
        );
        let pan = self.tool == Tool::Pan
            || (ui.input(|i| i.key_down(Key::Space))
                && self.gesture.is_none()
                && !ui.ctx().wants_keyboard_input())
            || resp.dragged_by(PointerButton::Secondary)
            || resp.dragged_by(PointerButton::Middle);
        let resp = resp.on_hover_cursor(if pan {
            CursorIcon::Grab
        } else if self.tool == Tool::Select {
            CursorIcon::Default
        } else {
            CursorIcon::Crosshair
        });
        let world = die_rect(d);
        let bounds = edit_bounds(d);
        let mut extent = if d.auto { self.extent(d) } else { world };
        if d.auto && self.preview && self.cols * self.rows * self.drawing.selected.len() <= 4096 {
            if let Some(r) = self.drawing.bounds() {
                let dx = (self.cols - 1) as f32 * self.pitch.x;
                let shift = if self.rows > 1 { self.tools.offset } else { 0. };
                extent = extent
                    .union(r.translate(vec2(shift, 0.)))
                    .union(r.translate(vec2(dx + shift, 0.)))
                    .union(r.translate(vec2(dx, 0.)))
                    .union(r.translate(vec2(0., (self.rows - 1) as f32 * self.pitch.y)));
            }
        }
        if self.gesture.is_none() && self.frame != Some(extent) {
            if d.auto && self.frame.is_some() && !self.frame.unwrap().contains_rect(extent) {
                self.fit();
            }
            self.frame = Some(extent);
        }
        let frame = self.frame.unwrap_or(world);
        let world_origin = vec2(d.offset(0), d.offset(1));
        let inner = area.shrink2(vec2(38., 39.)).translate(vec2(6., -2.));
        if let Some(pos) = resp.hover_pos() {
            let z = self.zoom;
            self.zoom = (z * (ui.input(|i| i.smooth_scroll_delta.y) * 0.004).exp())
                .clamp(if d.auto { 0.03 } else { 0.5 }, 100.);
            self.pan += (pos - inner.center() - self.pan) * (1. - self.zoom / z);
        }
        if pan && resp.dragged() {
            self.pan += resp.drag_delta();
        }
        let scale = (inner.width() / frame.width()).min(inner.height() / frame.height())
            * self.zoom
            * if d.auto { 0.84 } else { 1. };
        let limit = if d.auto {
            Vec2::splat(500000. * scale)
        } else {
            (world.size() * scale + inner.size()) * 0.5 - Vec2::splat(30.)
        };
        self.pan = self.pan.clamp(-limit, limit);
        let map = Map {
            zero: inner.center() + self.pan + vec2(-frame.center().x, frame.center().y) * scale,
            scale,
        };
        let die = map.rect(world);
        let snapped = |a: Pos2| {
            let s = self.snap as f32;
            bounds.clamp((a / s).round() * s)
        };
        let shift = ui.input(|i| i.modifiers.shift);
        let pos = resp
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()))
            .unwrap_or(area.center());
        let raw = map.model(pos);
        let mut q = self.snap_edges(raw, snapped(raw), scale, d);
        if !shift && self.options.diagonal && matches!(self.tool, Tool::Wire | Tool::Polygon) {
            if let Some(&a) = self.vertices.last() {
                let delta = q - a;
                let (x, y) = (delta.x.abs(), delta.y.abs());
                if x.min(y) < 0.414214 * x.max(y) {
                    if x > y {
                        q.y = a.y
                    } else {
                        q.x = a.x
                    }
                } else {
                    let dir = vec2(delta.x.signum(), delta.y.signum());
                    let limit = |k: usize| {
                        if dir[k] > 0. {
                            bounds.max[k] - a[k]
                        } else {
                            a[k] - bounds.min[k]
                        }
                    };
                    q = a + dir * ((x + y) * 0.5).round().min(limit(0)).min(limit(1));
                }
            }
        }
        if shift && matches!(self.tool, Tool::Wire | Tool::Polygon) {
            if let Some(last) = self.vertices.last() {
                let diff = (q - *last).abs();
                if diff.x > diff.y {
                    q.y = last.y
                } else {
                    q.x = last.x
                }
            }
        }
        if !pan && resp.drag_started_by(PointerButton::Primary) {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                let a = map.model(origin);
                if bounds.contains(a) || self.tool == Tool::Select {
                    self.tools.clone_drag = ui.input(|i| i.modifiers.alt);
                    self.start_drag(
                        a,
                        if self.tool == Tool::Select {
                            snapped(a)
                        } else {
                            self.snap_edges(a, snapped(a), scale, d)
                        },
                        scale,
                        shift,
                    );
                }
            }
        }
        if !pan && resp.clicked() && (bounds.contains(raw) || self.tool == Tool::Select) {
            self.click(raw, q, scale, shift, resp.double_clicked(), d);
        }
        if resp.secondary_clicked() {
            self.vertices.pop();
        }
        if let Some(Gesture::Move(a, _)) = &self.gesture {
            if shift {
                let delta = (q - *a).abs();
                if delta.x > delta.y {
                    q.y = a.y
                } else {
                    q.x = a.x
                }
            }
        }
        let marquee = self.gesture(
            q,
            resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()),
            d,
        );
        let p = ui.painter().with_clip_rect(area);
        p.rect_filled(area, 10, SOFT);
        let clip = area
            .shrink2(vec2(6., 8.))
            .intersect(if d.auto { area } else { die });
        let dp = p.with_clip_rect(clip);
        if d.auto {
            dp.rect_filled(map.rect(extent), 0, Color32::from_rgb(222, 239, 255));
        }
        dp.rect_filled(die, 0, WHITE);
        self.underlay(&dp, map, d);
        let grid_rect = if d.auto {
            area.shrink2(vec2(55., 36.))
        } else {
            die
        };
        let step = (nice(74. / scale) / self.snap as f32).round().max(1.) * self.snap as f32;
        let minor = if step >= 5. && step % 5. == 0. {
            step / 5.
        } else {
            step
        };
        for k in 0..2 {
            let min = map.model(grid_rect.intersect(area).left_bottom())[k].max(bounds.min[k]);
            let max = map.model(grid_rect.intersect(area).right_top())[k].min(bounds.max[k]);
            for i in (min / minor).ceil() as i32..=(max / minor).floor() as i32 {
                let v = i as f32 * minor;
                let main = (v / step - (v / step).round()).abs() < 0.001;
                let q = map.screen(pos2(v, v));
                let (a, b, t, align) = if k == 0 {
                    (
                        pos2(q.x, grid_rect.top()),
                        pos2(q.x, grid_rect.bottom()),
                        pos2(q.x, grid_rect.bottom().min(area.bottom() - 31.) + 5.),
                        Align2::CENTER_TOP,
                    )
                } else {
                    (
                        pos2(grid_rect.left(), q.y),
                        pos2(grid_rect.right(), q.y),
                        pos2(grid_rect.left().max(area.left() + 40.) - 5., q.y),
                        Align2::RIGHT_CENTER,
                    )
                };
                if self.grid {
                    line(
                        &dp,
                        a,
                        b,
                        if main {
                            Color32::from_rgb(220, 229, 243)
                        } else {
                            SOFT
                        },
                    );
                }
                if main {
                    txt(
                        &p,
                        t,
                        align,
                        format!("{:.1}", world_origin[k] + v * d.unit),
                        11.,
                        false,
                        MUTED,
                    );
                }
            }
        }
        if self.options.align && resp.hovered() && self.tool != Tool::Pan {
            let cursor = map.screen(q);
            let guide = Stroke::new(1., Color32::from_rgb(26, 174, 156));
            dp.line_segment(
                [pos2(cursor.x, clip.top()), pos2(cursor.x, clip.bottom())],
                guide,
            );
            dp.line_segment(
                [pos2(clip.left(), cursor.y), pos2(clip.right(), cursor.y)],
                guide,
            );
        }
        if let Some(g) = self.ghost {
            let original = Drawing::read(&self.masks[g]);
            for item in &self.draft(g).unwrap_or(&original).items {
                paint_item(&dp, item, map, false, true);
            }
        }
        if self.preview
            && !self.drawing.selected.is_empty()
            && self.cols * self.rows * self.drawing.selected.len() <= 4096
        {
            for y in 0..self.rows {
                for x in 0..self.cols {
                    if x + y == 0 {
                        continue;
                    }
                    let offset = self.pitch * vec2(x as f32, y as f32)
                        + vec2((y % 2) as f32 * self.tools.offset, 0.);
                    let next = Map {
                        zero: map.screen(offset.to_pos2()),
                        scale,
                    };
                    for &i in &self.drawing.selected {
                        let r = next.rect(self.drawing.items[i].bounds());
                        if d.auto || die.contains_rect(r.expand(-0.01)) {
                            paint_item(&dp, &self.drawing.items[i], next, false, true);
                        } else {
                            p.rect_stroke(
                                r,
                                0,
                                Stroke::new(1.5, Color32::LIGHT_RED),
                                StrokeKind::Inside,
                            );
                        }
                    }
                }
            }
        }
        for (i, item) in self.drawing.items.iter().enumerate() {
            paint_item(&dp, item, map, self.drawing.selected.contains(&i), false);
        }
        self.guides(&p, map, area, d);
        if resp.hovered() && !pan && self.gesture.is_none() {
            if let Some(item) = self.stamp(q, d) {
                paint_tinted(&dp, &item, map, false, BLUE.gamma_multiply(0.16), BLUE);
            }
        }
        p.rect_stroke(die, 0, Stroke::new(1., LINE), StrokeKind::Outside);
        if let Some(r) = self.drawing.bounds() {
            let nm = r.size() * d.unit;
            let r = map.rect(r);
            if self.tools.show_size && self.tool == Tool::Select && area.intersects(r) {
                self.dimension_lines(&p, map, r);
                if self.drawing.selected.len() == 1 && self.gesture.is_none() {
                    self.float_size(ui, area, r, d);
                }
            }
            if self.tools.show_size
                && self.tool == Tool::Select
                && area.intersects(r)
                && area.width() > 260.
                && area.height() > 142.
            {
                let mut label = format!("{:.1} × {:.1} nm", nm.x, nm.y);
                let mut ids = self.drawing.selected.iter();
                if let Some(&i) = ids.next() {
                    let a = &self.drawing.items[i];
                    if let Some(&j) = ids.next() {
                        let b = &self.drawing.items[j];
                        if ids.next().is_none()
                            && matches!(a, Item::Box(_) | Item::Circle(..))
                            && matches!(b, Item::Box(_) | Item::Circle(..))
                        {
                            label = format!(
                                "중심 {:.2}  ·  간격 {:.2} nm",
                                a.bounds().center().distance(b.bounds().center()) * d.unit,
                                ops::gap(a, b) * d.unit
                            );
                        }
                    } else if matches!(a, Item::Circle(..)) {
                        label = format!("지름 {:.1} nm", nm.x);
                    }
                }
                let font = FontId::proportional(13.);
                let galley = p.layout_no_wrap(label, font, WHITE);
                let size = galley.size() + vec2(18., 8.);
                if size.x + 16. < area.width() {
                    let y = if r.top() > area.top() + 70. {
                        r.top() - 25.
                    } else {
                        r.bottom() + 25.
                    };
                    let center = area
                        .shrink2(size * 0.5 + vec2(7., 12.))
                        .clamp(pos2(r.center().x, y));
                    p.rect_filled(Rect::from_center_size(center, size), 7, INK);
                    p.galley(center - galley.size() * 0.5, galley, WHITE);
                }
            }
            p.rect_stroke(r.expand(2.), 1, Stroke::new(1.5, BLUE), StrokeKind::Outside);
            if self.drawing.selected.len() == 1 && self.tool == Tool::Select {
                for pt in corners(r) {
                    p.rect(
                        Rect::from_center_size(pt, Vec2::splat(8.)),
                        2,
                        WHITE,
                        Stroke::new(1.5, BLUE),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        if self.nodes && self.drawing.selected.len() == 1 && self.tool == Tool::Select {
            if let Item::Path(path) = &self.drawing.items[*self.drawing.selected.first().unwrap()] {
                for &pt in &path.points {
                    p.circle(map.screen(pt.into()), 4., WHITE, Stroke::new(1.8, BLUE));
                }
            }
        }
        if let Some(r) = marquee {
            p.rect(
                map.rect(r),
                0,
                BLUE.gamma_multiply(0.12),
                Stroke::new(1., BLUE),
                StrokeKind::Inside,
            );
        }
        let mut pending = None;
        if let Some(Gesture::Draw(a)) = self.gesture {
            if let Some(item) = make(self.tool, a, q, d) {
                let sz = item.bounds().size() * d.unit;
                paint_item(&dp, &item, map, true, false);
                pending = Some(item);
                let badge = Rect::from_center_size(
                    area.shrink2(vec2(83., 22.)).clamp(pos + vec2(72., -23.)),
                    vec2(154., 28.),
                );
                p.rect_filled(badge, 7, INK);
                txt(
                    &p,
                    badge.center(),
                    Align2::CENTER_CENTER,
                    format!("{:.1} × {:.1} nm", sz.x, sz.y),
                    12.,
                    true,
                    WHITE,
                );
            }
        }
        if !self.vertices.is_empty() {
            let mut points: Vec<_> = self.vertices.iter().map(|&a| map.screen(a)).collect();
            if resp.hovered() {
                points.push(map.screen(q));
            }
            if self.tool == Tool::Wire && points.len() > 1 {
                dp.add(Shape::line(
                    points.clone(),
                    Stroke::new(self.wire * scale, BLUE.gamma_multiply(0.35)),
                ));
            }
            if points.len() > 1 {
                dp.add(Shape::line(points.clone(), Stroke::new(2., BLUE)));
            }
            for a in points {
                dp.circle(a, 4., WHITE, Stroke::new(2., BLUE));
            }
        }
        if resp.hovered() && bounds.contains(raw) && !pan {
            let point = map.screen(q);
            if self.tool != Tool::Select {
                line(
                    &dp,
                    pos2(grid_rect.left(), point.y),
                    pos2(grid_rect.right(), point.y),
                    Color32::from_black_alpha(40),
                );
                line(
                    &dp,
                    pos2(point.x, grid_rect.top()),
                    pos2(point.x, grid_rect.bottom()),
                    Color32::from_black_alpha(40),
                );
                dp.circle_filled(point, 2.5, BLUE);
            }
            txt(
                &p,
                area.right_top() + vec2(-12., 9.),
                Align2::RIGHT_TOP,
                format!(
                    "X  {:.1}    Y  {:.1} nm",
                    world_origin.x + q.x * d.unit,
                    world_origin.y + q.y * d.unit
                ),
                12.,
                true,
                INK,
            );
        }
        txt(
            &p,
            area.left_top() + vec2(12., 9.),
            Align2::LEFT_TOP,
            format!(
                "{} × {} nm    ·    {:.0}%",
                extent.width() * d.unit,
                extent.height() * d.unit,
                100. * self.zoom
            ),
            12.,
            true,
            MUTED,
        );
        if let Some((axis, nm)) = self.live.guide() {
            let mut a = world.min;
            let mut b = world.max;
            a[axis] = (nm - world_origin[axis]) / d.unit;
            b[axis] = a[axis];
            dp.add(Shape::dashed_line(
                &[map.screen(a), map.screen(b)],
                Stroke::new(1.4, Color32::from_rgb(234, 88, 57)),
                6.,
                4.,
            ));
        }
        pending
    }
}
fn nm(ui: &mut Ui, label: &str, v: &mut f32, u: f32, min: f32, max: f32) -> bool {
    ui.label(sub(label));
    let mut val = *v * u;
    let changed = ui
        .add(
            DragValue::new(&mut val)
                .update_while_editing(false)
                .speed(u)
                .range(min * u..=max * u)
                .max_decimals(3),
        )
        .changed();
    if changed {
        *v = (val / u).round().clamp(min, max);
    }
    changed
}
impl Editor {
    fn choose_tool(&mut self, tool: Tool) {
        if !matches!(tool, Tool::Select | Tool::Pan) {
            self.tools.tab = 0;
            self.preview = false;
        }
        if self.tool != tool {
            self.tool = tool;
            self.vertices.clear();
            self.error.clear();
        }
    }
    fn shortcuts(&mut self, ctx: &Context, d: &Die) {
        if ctx.wants_keyboard_input() || self.gesture.is_some() {
            return;
        }
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let mods = ctx.input(|i| {
            i.events
                .iter()
                .find_map(|e| {
                    if let Event::Key {
                        modifiers,
                        pressed: true,
                        ..
                    } = e
                    {
                        Some(*modifiers)
                    } else {
                        None
                    }
                })
                .unwrap_or(i.modifiers)
        });
        if mods.command {
            if key(Key::Z) || key(Key::Y) {
                self.history(mods.shift || key(Key::Y))
            }
            if key(Key::A) {
                self.tool = Tool::Select;
                self.vertices.clear();
                self.drawing.selected = (0..self.drawing.items.len()).collect();
            }
            if key(Key::D) {
                self.paste(self.drawing.chosen(), d)
            }
        } else {
            for (k, t) in [
                (Key::V, Tool::Select),
                (Key::R, Tool::Box),
                (Key::C, Tool::Circle),
                (Key::E, Tool::Oval),
                (Key::P, Tool::Polygon),
                (Key::W, Tool::Wire),
                (Key::H, Tool::Pan),
            ] {
                if key(k) {
                    self.choose_tool(t);
                }
            }
            if key(Key::Enter) && !self.vertices.is_empty() {
                self.finish_path(d);
            }
            if (key(Key::Delete) || key(Key::Backspace)) && self.vertices.pop().is_none() {
                self.edit(|a| {
                    a.delete();
                    Ok(())
                })
            }
            if key(Key::F) {
                self.fit()
            }
            for (k, v) in [
                (Key::ArrowUp, Vec2::Y),
                (Key::ArrowDown, -Vec2::Y),
                (Key::ArrowLeft, -Vec2::X),
                (Key::ArrowRight, Vec2::X),
            ] {
                if key(k) {
                    let snap = self.snap as f32;
                    self.edit(|a| {
                        a.move_by(v * snap * if mods.shift { 10. } else { 1. }, d);
                        Ok(())
                    });
                }
            }
        }
        if ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, Event::Copy | Event::Cut))
        }) || mods.command && (key(Key::C) || key(Key::X))
        {
            self.clipboard = self.drawing.chosen();
            if !self.clipboard.is_empty() {
                let mut copy = Mask {
                    name: "NanoFab".into(),
                    ..Default::default()
                };
                let mut shapes = self.clipboard.clone();
                // The external mask format has unsigned rectangle corners.
                if let Some(r) = self.drawing.bounds() {
                    let shift = -r.min.floor().to_vec2().min(Vec2::ZERO);
                    for item in &mut shapes {
                        item.translate(shift);
                    }
                }
                Drawing {
                    cells: vec![],
                    rules: Default::default(),
                    repeats: vec![],
                    items: shapes,
                    selected: BTreeSet::new(),
                }
                .write(&mut copy);
                if let Ok(json) = serde_json::to_string(&copy) {
                    ctx.copy_text(json);
                }
            }
            if key(Key::X) || ctx.input(|i| i.events.contains(&Event::Cut)) {
                self.edit(|a| {
                    a.delete();
                    Ok(())
                });
            }
        }
        if mods.command && key(Key::V)
            || ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_))))
        {
            self.paste(self.clipboard.clone(), d);
        }
    }
    fn shape_panel(
        &mut self,
        ui: &mut Ui,
        p: &Project,
        step: usize,
        d: &Die,
        action: &mut Outcome,
    ) {
        if self.tool == Tool::Wire {
            ui.horizontal(|ui| {
                nm(
                    ui,
                    "배선 폭 (nm)",
                    &mut self.wire,
                    d.unit,
                    1.,
                    d.w.max(d.d) as f32,
                );
            });
        }
        if matches!(self.tool, Tool::Wire | Tool::Polygon) {
            ui.horizontal(|ui| {
                if ui.button("그리기 완료").clicked() {
                    self.finish_path(d)
                }
                if ui.button("마지막 점 삭제").clicked() {
                    self.vertices.pop();
                }
            });
        }
        if !self.drawing.selected.is_empty() && self.vertices.is_empty() && !self.discard {
            ui.horizontal(|ui| {
                for (axis, label) in [(1, "적용 후 XZ"), (0, "적용 후 YZ")] {
                    if ui
                        .button(label)
                        .on_hover_text(
                            "변경 사항을 적용하고 선택 영역 중심의 단면과 층 정보를 엽니다",
                        )
                        .clicked()
                    {
                        match self.apply_draft(p, step) {
                            Ok(next) => {
                                let cut = self
                                    .through_selection(&p.die, &next.die)
                                    .map(|pt| (axis, pt));
                                *action = Outcome::Apply(Box::new(next), cut);
                            }
                            Err(e) => self.error = e,
                        }
                    }
                }
            });
            ui.separator();
        }
        self.properties(ui, d);
    }
    fn properties(&mut self, ui: &mut Ui, d: &Die) {
        let u = d.unit;
        let bounds = edit_bounds(d);
        self.dimensions(ui, d);
        if self.tool == Tool::Select && !self.drawing.selected.is_empty() {
            ui.checkbox(&mut self.tools.show_size, "도면에 선택 치수 표시")
                .on_hover_text(
                    "원·사각형 두 개를 선택하면 중심 거리와 가장 가까운 간격을 표시합니다",
                );
        }
        self.cad_panel(ui, d);
        self.ops_panel(ui, d);
        self.rotate(ui, d);
        let selected = self.drawing.selected.len();
        ui.label(title(format!(
            "선택 {selected}   /   전체 {}",
            self.drawing.items.len()
        )));
        ui.horizontal(|ui| {
            if ui.button("모두 선택").clicked() {
                self.drawing.selected = (0..self.drawing.items.len()).collect();
                self.tool = Tool::Select;
                self.vertices.clear();
            }
            if ui.button("해제").clicked() {
                self.drawing.selected.clear();
            }
            if ui.button("삭제").clicked() {
                self.edit(|a| {
                    a.delete();
                    Ok(())
                });
            }
        });
        if let Some(r) = self.drawing.bounds() {
            let mut a = r.min;
            let mut size = r.size();
            let mut changed = false;
            let circle = selected == 1
                && matches!(
                    self.drawing.items[*self.drawing.selected.first().unwrap()],
                    Item::Circle(..)
                );
            if circle {
                a = r.center();
            }
            ui.label(sub(if circle {
                "중심 및 지름 · nm"
            } else {
                "왼쪽 아래 위치와 크기 · nm"
            }));
            ui.horizontal(|ui| {
                for (k, label) in ["X", "Y"].into_iter().enumerate() {
                    let origin = d.offset(k) / u;
                    let mut coord = a[k] + origin;
                    if nm(
                        ui,
                        label,
                        &mut coord,
                        u,
                        bounds.min[k] + origin,
                        bounds.max[k] + origin,
                    ) {
                        a[k] = (coord - origin).round();
                        changed = true;
                    }
                }
            });
            if selected == 1 {
                let i = *self.drawing.selected.first().unwrap();
                if matches!(self.drawing.items[i], Item::Path(_))
                    && ui.checkbox(&mut self.nodes, "꼭짓점 편집").changed()
                {
                    self.tool = Tool::Select;
                    self.vertices.clear();
                }
                let mut width = if let Item::Path(path) = &self.drawing.items[i] {
                    path.width
                } else {
                    0.
                };
                ui.horizontal(|ui| {
                    if width > 0. {
                        changed |= nm(ui, "선폭", &mut width, u, 1., bounds.size().max_elem());
                    } else if circle {
                        changed |= nm(ui, "지름", &mut size.x, u, 1., bounds.size().min_elem());
                    } else {
                        changed |= nm(ui, "폭", &mut size.x, u, 1., bounds.width());
                        changed |= nm(ui, "높이", &mut size.y, u, 1., bounds.height());
                    }
                });
                if changed {
                    let old = &self.drawing.items[i];
                    let mut item = if circle {
                        Item::Circle(a, size.x / 2.)
                    } else if width > 0. {
                        let mut shape = old.clone();
                        if let Item::Path(path) = &mut shape {
                            path.width = width;
                        }
                        shape.translate(a - r.min);
                        shape
                    } else {
                        old.resized(Rect::from_min_size(a, size))
                    };
                    if !d.auto && !item.valid(d) {
                        let b = item.bounds();
                        let offset = (die_rect(d).max - b.max).min(Vec2::ZERO)
                            - b.min.to_vec2().min(Vec2::ZERO);
                        item.translate(offset);
                    }
                    if item.valid(d) {
                        self.numeric.get_or_insert_with(|| self.drawing.clone());
                        self.drawing.items[i] = item;
                    } else {
                        self.error = "도형이 도면보다 큽니다".into();
                    }
                }
            } else {
                ui.label(sub(format!("폭 {} × 높이 {} nm", size.x * u, size.y * u)));
                if changed {
                    self.numeric.get_or_insert_with(|| self.drawing.clone());
                    self.drawing.move_by(a - r.min, d);
                }
            }
            if let Some(old) = self.numeric.as_ref() {
                if let Err(e) = self.drawing.reconcile(old) {
                    self.drawing = old.clone();
                    self.error = e;
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                if let Some(old) = self.numeric.take() {
                    self.remember(old);
                }
            }
            ui.horizontal(|ui| {
                if ui.button("복제").on_hover_text("Ctrl+D").clicked() {
                    self.paste(self.drawing.chosen(), d);
                }
                if ui.button("복사").clicked() {
                    self.clipboard = self.drawing.chosen();
                }
                if ui.button("90° 회전").clicked() {
                    self.transform(d, 2)
                }
            });
            ui.horizontal(|ui| {
                if ui.button("좌우 반전").clicked() {
                    self.transform(d, 0)
                }
                if ui.button("상하 반전").clicked() {
                    self.transform(d, 1)
                }
            });
            if selected > 1 {
                ui.horizontal(|ui| {
                    for (i, name) in ["왼쪽", "중앙", "오른쪽"].iter().enumerate() {
                        if ui.button(*name).clicked() {
                            self.transform(d, 3 + i)
                        }
                    }
                });
                ui.horizontal(|ui| {
                    for (i, name) in ["아래", "중간", "위"].iter().enumerate() {
                        if ui.button(*name).clicked() {
                            self.transform(d, 6 + i)
                        }
                    }
                });
            }
        } else {
            ui.label(sub(
                "도형을 선택하면 치수와 위치를 직접 입력할 수 있습니다.",
            ));
        }
        if !self.clipboard.is_empty() && ui.button("붙여넣기").clicked() {
            self.paste(self.clipboard.clone(), d)
        }
        ui.separator();
        self.overlay_and_items(ui, d);
    }
    fn array_panel(&mut self, ui: &mut Ui, d: &Die) {
        let selected = self.drawing.selected.len();
        let u = d.unit;
        let bounds = edit_bounds(d);
        if !self.preview && self.array_list(ui, d) {
            return;
        }
        ui.label(title(format!("배열 복제  ·  선택 {selected}개")));
        if selected == 0 {
            ui.label(sub("도형을 선택한 뒤 배열을 만드세요"));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(sub("원본 포함 · 피치 nm"));
            ui.checkbox(&mut self.preview, "미리보기")
                .on_hover_text("켜진 동안 상단 적용 버튼은 배열까지 반영합니다");
        });
        ui.horizontal(|ui| {
            ui.label("열");
            ui.add(DragValue::new(&mut self.cols).range(1..=4096));
            ui.label("행");
            ui.add(DragValue::new(&mut self.rows).range(1..=4096));
        });
        ui.horizontal(|ui| {
            nm(
                ui,
                "X",
                &mut self.pitch.x,
                u,
                -bounds.width(),
                bounds.width(),
            );
            nm(
                ui,
                "Y",
                &mut self.pitch.y,
                u,
                -bounds.height(),
                bounds.height(),
            );
        });
        self.array_controls(ui, d);
        ui.add(
            TextEdit::singleline(&mut self.array_name)
                .char_limit(36)
                .hint_text("배열 이름 (선택)")
                .desired_width(210.),
        );
        ui.add_enabled_ui(selected > 0, |ui| {
            if button(
                ui,
                &format!("{} × {} 배열 만들기", self.cols, self.rows),
                true,
            )
            .clicked()
            {
                let (cols, rows, pitch) = (self.cols, self.rows, self.pitch);
                let offset = self.tools.offset;
                let name = self.array_name.clone();
                self.edit(|a| {
                    a.array_shifted(cols, rows, pitch, offset, d)?;
                    a.name_last(&name);
                    Ok(())
                });
                if !self.error.is_empty() {
                    return;
                }
                self.array_name.clear();
                self.preview = false;
                self.tool = Tool::Select;
                self.vertices.clear();
            }
        });
        ui.separator();
    }
    fn overlay_and_items(&mut self, ui: &mut Ui, d: &Die) {
        let u = d.unit;
        ui.label(title("다른 마스크 겹쳐 보기"));
        ComboBox::from_id_salt("mask-ghost")
            .width(200.)
            .selected_text(self.ghost.map_or("없음", |i| self.masks[i].name.as_str()))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.ghost, None, "없음");
                for (i, m) in self.masks.iter().enumerate() {
                    if i != self.index {
                        ui.selectable_value(&mut self.ghost, Some(i), &m.name);
                    }
                }
            });
        if let Some(i) = self.ghost {
            if ui
                .button("겹친 도형 가져오기")
                .on_hover_text("현재 마스크에 같은 위치로 복사")
                .clicked()
            {
                let items = self
                    .draft(i)
                    .cloned()
                    .unwrap_or_else(|| Drawing::read(&self.masks[i]))
                    .items;
                self.edit(|a| a.insert(items, d));
                self.tool = Tool::Select;
            }
        }
        ui.collapsing("도형 목록", |ui| {
            for (i, item) in self.drawing.items.iter().enumerate() {
                let label = match item {
                    Item::Box(_) => "사각형",
                    Item::Circle(..) => "원",
                    Item::Path(p) if p.width > 0. => "배선",
                    _ => "다각형",
                };
                let r = item.bounds();
                if ui
                    .selectable_label(
                        self.drawing.selected.contains(&i),
                        format!(
                            "{}  {}   {:.1} × {:.1}",
                            i + 1,
                            label,
                            r.width() * u,
                            r.height() * u
                        ),
                    )
                    .clicked()
                {
                    self.drawing.selected.clear();
                    self.drawing.selected.insert(i);
                    self.tool = Tool::Select;
                    self.vertices.clear();
                }
            }
        });
    }
    pub(super) fn show(&mut self, ctx: &Context, p: &Project, step: usize) -> Outcome {
        if self.tools.process.is_none() {
            self.tools.process = Some(p.steps[step].clone());
            if p.steps[step].follows() {
                self.link_to_drawing(&p.steps[step], p.die.axes()[2]);
            }
            if let Some((unit, mut shapes)) =
                ctx.data_mut(|m| m.get_temp::<(f32, Vec<Item>)>("mask-buffer".into()))
            {
                let factor = unit / p.die.unit;
                for shape in &mut shapes {
                    shape.map(|q| q * factor);
                    match shape {
                        Item::Circle(_, r) => *r *= factor,
                        Item::Path(path) => path.width *= factor,
                        _ => (),
                    }
                }
                self.clipboard = shapes;
            }
        }
        let mut layout = p.die.layout();
        layout.auto = self.auto;
        let d = &layout;
        let mut action = Outcome::Editing;
        let size = if self.expanded {
            ctx.screen_rect().size() - vec2(22., 24.)
        } else {
            (ctx.screen_rect().size() - vec2(64., 68.)).min(vec2(1520., 910.))
        };
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        if esc {
            if self.gesture.is_some() {
                self.cancel_drag()
            } else if !self.vertices.is_empty() {
                self.vertices.clear();
            } else if self.discard {
                self.discard = false;
            } else if !ctx.wants_keyboard_input() {
                self.tool = Tool::Select;
                self.drawing.selected.clear();
            }
        }
        if !self.discard && !self.masks[self.index].extra.contains_key("nativeLocked") {
            self.shortcuts(ctx, d);
        }
        Modal::new("mask_edit".into())
            .show(ctx, |ui| self.dialog(ui, p, step, d, size, &mut action));
        if !matches!(action, Outcome::Editing) && !self.clipboard.is_empty() {
            ctx.data_mut(|m| m.insert_temp("mask-buffer".into(), (d.unit, self.clipboard.clone())));
        }
        action
    }
    fn dialog(
        &mut self,
        ui: &mut Ui,
        p: &Project,
        step: usize,
        d: &Die,
        size: Vec2,
        action: &mut Outcome,
    ) {
        ui.set_width(size.x);
        ui.set_min_height(size.y);
        ui.spacing_mut().item_spacing = vec2(7., 7.);
        ui.spacing_mut().button_padding = vec2(if size.x < 1100. { 4. } else { 8. }, 4.);
        ui.horizontal(|ui| {
            if size.x > 1100. {
                ui.label(RichText::new("마스크 편집").font(bold(17.)));
            }
            ui.toggle_value(&mut self.expanded, "전체 화면");
            ui.separator();
            let mut active = self.index;
            ComboBox::from_id_salt("mask-switch")
                .width(135.)
                .selected_text(&self.masks[active].name)
                .show_ui(ui, |ui| {
                    for (i, m) in self.masks.iter().enumerate() {
                        ui.selectable_value(&mut active, i, &m.name);
                    }
                });
            if active != self.index {
                self.switch(active)
            }
            ui.add(
                TextEdit::singleline(&mut self.masks[self.index].name)
                    .desired_width(132.)
                    .hint_text("마스크 이름")
                    .char_limit(60),
            );
            let mut locked = self.masks[self.index].extra.contains_key("nativeLocked");
            if ui
                .checkbox(&mut locked, "잠금")
                .on_hover_text("현재 마스크 편집 잠금")
                .changed()
            {
                if locked {
                    self.cancel_drag();
                    self.preview = false;
                    self.vertices.clear();
                    self.masks[self.index]
                        .extra
                        .insert("nativeLocked".into(), true.into());
                } else {
                    self.masks[self.index].extra.remove("nativeLocked");
                }
            }
            if ui
                .add_enabled(self.masks.len() < 320, Button::new("+ 새 마스크"))
                .clicked()
            {
                self.masks.push(Mask {
                    name: format!("Mask {}", self.masks.len() + 1),
                    ..Default::default()
                });
                self.switch(self.masks.len() - 1);
            }
            if ui
                .add_enabled(self.masks.len() < 320, Button::new("사본"))
                .on_hover_text("공유 마스크를 복사해 이 단계만 편집")
                .clicked()
            {
                self.copy_mask();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.discard {
                    if button(ui, "편집 취소 확인", false).clicked() {
                        *action = Outcome::Cancel;
                    }
                    if button(ui, "계속 편집", true).clicked() {
                        self.discard = false;
                    }
                } else {
                    let shared = p
                        .steps
                        .iter()
                        .enumerate()
                        .any(|(i, s)| i != step && s.mask == self.index as i32);
                    if button(
                        ui,
                        if self.preview {
                            if shared {
                                "배열 공유 적용"
                            } else {
                                "배열 포함 적용"
                            }
                        } else if shared {
                            "공유 적용"
                        } else {
                            "이 단계에 적용"
                        },
                        true,
                    )
                    .on_hover_text(if shared {
                        "같은 마스크를 사용하는 모든 단계에 반영합니다"
                    } else {
                        "현재 단계에 적용합니다"
                    })
                    .on_hover_text("Ctrl+Enter")
                    .clicked()
                        || ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter))
                    {
                        if !self.vertices.is_empty() {
                            self.finish_path(d);
                        }
                        if self.vertices.is_empty() {
                            match self.apply_draft(p, step) {
                                Ok(next) => *action = Outcome::Apply(Box::new(next), None),
                                Err(e) => self.error = e,
                            }
                        }
                    }
                    if button(ui, "취소", false).clicked() {
                        if self.auto != p.die.auto
                            || self.tools.process.as_ref() != Some(&p.steps[step])
                            || self.index as i32 != p.steps[step].mask
                            || self.masks != p.masks
                            || !self.vertices.is_empty()
                            || self.masks.iter().enumerate().any(|(i, m)| {
                                self.draft(i)
                                    .is_some_and(|d| d.items != Drawing::read(m).items)
                            })
                        {
                            self.discard = true;
                        } else {
                            *action = Outcome::Cancel;
                        }
                    }
                    ui.checkbox(&mut self.auto, "자동 확장").on_hover_text(
                        "도면 밖에 그리거나 배열을 만들면 XY와 공정 높이를 자동 확장합니다",
                    );
                }
            });
        });
        ui.separator();
        let locked = self.masks[self.index].extra.contains_key("nativeLocked");
        ui.horizontal(|ui| {
            for (tool, name, tip) in [
                (
                    Tool::Select,
                    "선택",
                    "V · 클릭 또는 드래그로 여러 도형 선택",
                ),
                (Tool::Box, "사각형", "R · 모서리에서 드래그"),
                (Tool::Circle, "원", "C · 중심에서 드래그"),
                (Tool::Oval, "타원", "E · 영역 드래그"),
                (Tool::Polygon, "다각형", "P · 첫 점을 다시 찍거나 더블클릭"),
                (Tool::Wire, "배선", "W · 경로를 찍고 더블클릭"),
                (Tool::Pan, "이동", "H · 화면 이동"),
            ] {
                if ui
                    .selectable_label(
                        self.tool == tool,
                        RichText::new(name)
                            .font(bold(13.))
                            .color(if self.tool == tool { BLUE } else { INK }),
                    )
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.choose_tool(tool);
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    !locked && (!self.undo.is_empty() || !self.vertices.is_empty()),
                    Button::new("실행 취소"),
                )
                .clicked()
            {
                self.history(false)
            }
            if ui
                .add_enabled(!locked && !self.redo.is_empty(), Button::new("다시"))
                .clicked()
            {
                self.history(true)
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("맞춤").clicked() {
                    self.fit()
                }
                ui.checkbox(&mut self.grid, "격자");
                ComboBox::from_id_salt("mask-snap")
                    .width(86.)
                    .selected_text(format!("{} nm", self.snap as f32 * d.unit))
                    .show_ui(ui, |ui| {
                        for n in [1, 2, 4, 5, 10, 20, 50] {
                            ui.selectable_value(
                                &mut self.snap,
                                n,
                                format!("{} nm", n as f32 * d.unit),
                            );
                        }
                    });
                ui.label(sub("스냅"));
            });
        });
        let body = Rect::from_min_max(ui.cursor().min, ui.max_rect().min + size - vec2(0., 42.));
        let id = Id::new("mask-split");
        let mut ratio = ui.data(|m| m.get_temp::<f32>(id)).unwrap_or(0.285);
        let max = (body.width() - 566.).max(244.);
        let preview_w = (body.width() * ratio).clamp(244., max);
        let canvas = Rect::from_min_max(body.min, body.max - vec2(266. + preview_w, 0.));
        let grip = Rect::from_center_size(
            canvas.right_center() + vec2(6., 0.),
            vec2(11., body.height()),
        );
        let drag = ui
            .interact(grip, id, Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeHorizontal)
            .on_hover_text("미리보기 폭 조절 · 더블클릭 초기화");
        if drag.double_clicked() {
            ratio = 0.285;
        } else if drag.dragged() {
            ratio = (preview_w - drag.drag_delta().x).clamp(244., max) / body.width();
        }
        ui.data_mut(|m| m.insert_temp(id, ratio));
        ui.painter().rect_filled(
            Rect::from_center_size(grip.center(), vec2(4., 55.)),
            2,
            if drag.hovered() || drag.dragged() {
                BLUE
            } else {
                LINE
            },
        );
        let pending = ui
            .scope_builder(UiBuilder::new().max_rect(canvas), |ui| {
                if locked {
                    ui.disable();
                }
                self.canvas(ui, canvas, d)
            })
            .inner;
        if self.drawing.selected.is_empty() {
            self.preview = false;
        }
        let selection = self.drawing.bounds();
        if self.tools.last.map(|r| r.size()) != selection.map(|r| r.size())
            && !self.preview
            && self.gesture.is_none()
        {
            self.tools.last = selection;
            if let Some(b) = selection {
                self.pitch = (b.size() * 1.5)
                    .ceil()
                    .max(b.size().ceil() + Vec2::splat(1.));
                self.tools.offset = 0.;
                if let Some(Item::Circle(_, r)) = self
                    .drawing
                    .selected
                    .first()
                    .map(|&i| &self.drawing.items[i])
                {
                    self.tools.diameter = 2. * r;
                }
            }
        }
        let preview = Rect::from_min_size(
            canvas.right_top() + vec2(12., 0.),
            vec2(preview_w, body.height()),
        );
        let sidebar = Rect::from_min_max(body.right_top() - vec2(242., 0.), body.max);
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("mask-properties")
                .max_rect(sidebar),
            |ui| {
                ui.set_clip_rect(sidebar);
                if locked {
                    ui.disable();
                }
                panel_scroll(ui);
                segment(
                    ui,
                    &["도형", "배열", "레이어", "공정"],
                    &mut self.tools.tab,
                    59.,
                );
                ScrollArea::vertical()
                    .id_salt(("tab", self.tools.tab))
                    .max_height(sidebar.height() - 40.)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tools.tab {
                        1 => self.array_panel(ui, d),
                        2 => {
                            self.cross_panel(ui, d);
                            self.whole(ui, p, step, d);
                            self.layers(ui, d)
                        }
                        3 => self.process_panel(ui, p, step),
                        _ => self.shape_panel(ui, p, step, d, action),
                    });
            },
        );
        // Include an in-progress drag in the disposable project only. Undo and
        // Apply still see precisely the drawing committed on pointer release.
        let selected = pending
            .as_ref()
            .map(Item::bounds)
            .or_else(|| self.drawing.bounds())
            .or_else(|| self.drawing.items.first().map(Item::bounds));
        let center = selected.map(|r| {
            let c = r.center();
            pos2(c.x * d.unit + d.offset(0), c.y * d.unit + d.offset(1))
        });
        let draft = if let Some(item) = pending {
            self.drawing.items.push(item);
            let draft = self.commit(p, step);
            self.drawing.items.pop();
            draft
        } else {
            self.commit(p, step)
        };
        let preview_die = draft
            .as_ref()
            .map(|next| next.die.clone())
            .map_err(Clone::clone);
        ui.scope_builder(
            UiBuilder::new().id_salt("live-mask").max_rect(preview),
            |ui| {
                ui.set_clip_rect(preview);
                self.live.mask_panel(
                    ui,
                    p,
                    if self.tools.final_view {
                        p.steps.len() - 1
                    } else {
                        step
                    },
                    draft,
                    center,
                    false,
                );
            },
        );
        let hint=match self.tool {
                _ if p.steps[step].follows()=>"적용 시 하부 연동이 해제되고 고정 도형으로 바뀝니다.",
                _ if self.preview=>"배열 미리보기 중  ·  상단 적용 시 배열도 함께 저장됩니다",Tool::Select=>"Alt 드래그 복제   ·   Shift 축 고정 / 추가 선택   ·   Space 이동",
                Tool::Circle|Tool::Box|Tool::Oval=>"클릭으로 지정 치수 배치   ·   드래그로 직접 그리기   ·   V 선택",
                Tool::Polygon|Tool::Wire=>"점을 찍어 연결   ·   Shift 가로·세로 고정   ·   더블클릭 또는 Enter 완료   ·   Esc 중단",
                Tool::Pan=>"드래그로 이동   ·   휠로 확대   ·   F 화면 맞춤",

            };
        let left = body.left_bottom() + vec2(4., 22.);
        let uses = p
            .steps
            .iter()
            .filter(|s| s.mask == self.index as i32)
            .count();
        txt(
            ui.painter(),
            left,
            Align2::LEFT_CENTER,
            if self.error.is_empty() {
                hint
            } else {
                self.error.as_str()
            },
            12.,
            false,
            if self.error.is_empty() {
                MUTED
            } else {
                Color32::DARK_RED
            },
        );
        let sharing = match uses {
            0 => "새 마스크".to_string(),
            1 => "1단계 사용".to_string(),
            _ => format!("{uses}단계 공유"),
        };
        let (summary, color) = if self.auto {
            match preview_die {
                Ok(next) => {
                    let [px, py, _] = next.axes();
                    let size = format!("{} × {} nm", next.w as f32 * px, next.d as f32 * py);
                    let est = p.estimate_on(&next);
                    if est.risk_16gb {
                        (format!("{size}  ·  16 GB 초과 가능"), Color32::DARK_RED)
                    } else {
                        (
                            format!("{sharing}  ·  {size}  ·  약 {:.0} MiB", est.mib),
                            MUTED,
                        )
                    }
                }
                Err(e) => (e, Color32::DARK_RED),
            }
        } else {
            (
                format!("{sharing}   ·   휠 확대   ·   우클릭 드래그 이동"),
                MUTED,
            )
        };
        txt(
            ui.painter(),
            body.right_bottom() + vec2(-5., 22.),
            Align2::RIGHT_CENTER,
            summary,
            12.,
            false,
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mask_copy_only_rebinds_the_edited_step_on_apply() {
        let p = Project::automatic_example(0);
        let last = p.steps.len() - 1;
        let shared = p.steps[last].mask as usize;
        let mut ed = Editor::new(&p, shared);
        ed.copy_mask();
        ed.drawing.items.pop();
        let next = ed.commit(&p, last).unwrap();
        assert_eq!(&next.masks[..p.masks.len()], p.masks);
        assert_eq!(&next.steps[..last], &p.steps[..last]);
        assert_eq!(next.steps[last].mask as usize, p.masks.len());
        assert_eq!(
            next.masks.last().unwrap().rects.len() + 1,
            p.masks[shared].rects.len()
        );
    }

    #[test]
    fn grow_all_sides_in_signed_layout_across_masks() {
        let mut p = Project::automatic_example(0)
            .regrid([5., 2.5, 0.5])
            .unwrap();
        let original = p.masks[0].rects[0];
        let d = p.die.layout();
        let step = p.steps.len() - 1;
        let i = p.masks.len();
        let mut ed = Editor::new(&p, i);
        ed.drawing
            .insert(
                vec![Item::Box(Rect::from_min_max(pos2(-3., -2.), pos2(3., 3.)))],
                &d,
            )
            .unwrap();
        ed.drawing
            .array(2, 2, vec2(d.w as f32, d.d as f32), &d)
            .unwrap();
        ed.switch(1);
        ed.drawing
            .insert(vec![Item::Circle(pos2(-4., 0.), 3.)], &d)
            .unwrap();
        ed.switch(i);
        assert_eq!(ed.padding(&p), [4, 3, 2, 3]);
        let next = ed.commit(&p, step).unwrap();
        assert_eq!(next.die.origin, [-200, -75]);
        assert_eq!(ed.through_selection(&p.die, &next.die), Some([54, 81]));
        assert_eq!(next.die.w, p.die.w + 6);
        assert_eq!(
            next.masks[0].rects[0],
            [
                original[0] + 8,
                original[1] + 3,
                original[2] + 8,
                original[3] + 3
            ]
        );
        assert_eq!(next.masks[i].rects[0], [5, 1, 11, 6]);
        assert_eq!(next.masks[i].rects.len(), 4);
        assert_eq!(next.masks[1].circles.last(), Some(&[4., 3., 3.]));
        assert_eq!(p.masks.len(), i);
        ed.auto = false;
        assert!(ed.commit(&p, step).is_err());
        ed.auto = true;
        ed.drawing.move_by(vec2(30000., 0.), &d);
        assert!(ed.commit(&p, step).is_err());
        p.set_auto(false);
        assert_eq!(p.version, 2);
    }
    #[test]
    fn negative_boolean_and_wire_bounds() {
        let p = Project::automatic_example(0);
        let mut ed = Editor::new(&p, p.masks.len());
        let d = p.die.layout();
        ed.drawing
            .insert(
                vec![
                    Item::Box(Rect::from_min_max(pos2(-10., -10.), pos2(2., 2.))),
                    Item::Box(Rect::from_min_max(pos2(-5., -5.), pos2(10., 10.))),
                ],
                &d,
            )
            .unwrap();
        ed.drawing.combine(&d, 2, false).unwrap();
        assert_eq!(ed.drawing.bounds().unwrap().min, pos2(-5., -5.));
        ed.drawing
            .insert(
                vec![Item::Path(Outline {
                    points: vec![[-8., -8.], [2., 2.]],
                    width: 5.,
                })],
                &d,
            )
            .unwrap();
        assert_eq!(ed.padding(&p), [11, 11, 0, 0]);
        let next = ed.commit(&p, p.steps.len() - 1).unwrap();
        let m = next.masks.last().unwrap();
        assert_eq!(m.paths[0].points[0], [3., 3.]);
        assert_eq!(m.rects[0], [6, 6, 13, 13]);
    }
    #[test]
    fn array_is_atomic_and_group_stays_on_die() {
        let d = Die::default();
        let mut a = Drawing::default();
        a.insert(vec![Item::Circle(pos2(10., 10.), 4.)], &d)
            .unwrap();
        a.array(4, 3, vec2(30., 40.), &d).unwrap();
        assert_eq!(a.items.len(), 12);
        assert_eq!(a.selected.len(), 12);
        let before = a.clone();
        assert!(a.array(3, 1, vec2(50., 0.), &d).is_err());
        assert!(a == before);
        assert!(a.array(4096, 4096, vec2(1., 1.), &d).is_err());
        a.move_by(vec2(-40., -80.), &d);
        assert_eq!(a.bounds().unwrap().min, Pos2::ZERO);
        a.move_by(vec2(1000., 1000.), &d);
        assert_eq!(a.bounds().unwrap().max, die_rect(&d).max);
    }
    #[test]
    fn draw_edit_undo_and_switch() {
        let p = example(0);
        let d = &p.die;
        let n = p.masks.len();
        let mut ed = Editor::new(&p, n);
        ed.tool = Tool::Wire;
        for (i, x) in [10., 30., 50., 50.].into_iter().enumerate() {
            let q = pos2(x, 10.);
            ed.click(q, q, 3., false, i > 0, d);
        }
        assert_eq!(ed.drawing.items.len(), 1);
        ed.nodes = true;
        ed.tool = Tool::Select;
        ed.start_drag(pos2(30., 10.), pos2(30., 10.), 3., false);
        ed.gesture(pos2(30., 60.), true, d);
        let edited = ed.drawing.clone();
        assert!(edited.bounds().unwrap().height() > 50.);
        ed.history(false);
        assert!(ed.drawing.bounds().unwrap().height() < 10.);
        ed.history(true);
        assert!(edited == ed.drawing);
        ed.switch(0);
        assert_eq!(p.masks.len(), n);
        ed.switch(n);
        assert!(ed.drawing.items == edited.items);
    }
    #[test]
    fn transform_and_marquee() {
        let p = example(0);
        let d = &p.die;
        let mut ed = Editor::new(&p, p.masks.len());
        ed.tool = Tool::Select;
        for x in [10., 30.] {
            ed.drawing
                .insert(
                    vec![Item::Box(Rect::from_min_size(pos2(x, x), vec2(10., 8.)))],
                    d,
                )
                .unwrap();
        }
        ed.start_drag(Pos2::ZERO, Pos2::ZERO, 2., false);
        ed.gesture(pos2(60., 60.), true, d);
        assert_eq!(ed.drawing.selected.len(), 2);
        ed.transform(d, 3);
        assert_eq!(ed.drawing.bounds().unwrap().width(), 10.);
        ed.transform(d, 2);
        assert_eq!(ed.drawing.bounds().unwrap().height(), 10.);
        let mut m = Mask::default();
        ed.drawing.write(&mut m);
        assert!(ed.drawing.items == Drawing::read(&m).items);
    }
}
#[test]
fn overlapping_shapes_apply_as_a_union_on_the_first_try() {
    let p: Project = serde_json::from_str(include_str!("../examples/Target-DOE.json")).unwrap();
    let mut ed = Editor::new(&p, 0);
    for x in [47., 48.] {
        ed.drawing.items[1] = Item::Circle(pos2(x, 25.), 10.);
        let applied = ed.apply_draft(&p, 3).unwrap();
        applied.validate().unwrap();
        assert_eq!(applied.masks[0].circles[1][0], x);
        let shape = |m: &Mask| {
            crate::engine::raster(
                &applied.die,
                m,
                &Step::new("etch", 1, 5., 0),
                [applied.die.w, applied.die.d],
            )
        };
        let union = shape(&applied.masks[0]);
        let mut mask = applied.masks[0].clone();
        mask.circles.remove(1);
        let a = shape(&mask);
        mask.circles = vec![[x, 25., 10.]];
        let b = shape(&mask);
        assert!(a.iter().zip(&b).any(|(&a, &b)| a && b));
        assert!(union
            .iter()
            .zip(a.iter().zip(&b))
            .all(|(&m, (&a, &b))| m == (a || b)));
    }
    assert_eq!(p.masks[0].circles[1][0], 65.);
}
