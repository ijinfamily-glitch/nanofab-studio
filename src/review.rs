use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize)]
struct Bookmark {
    cam: Camera,
    #[serde(default)]
    opacity: Option<Vec<u8>>,
    s: Slice,
    ab: Option<[usize; 4]>,
    zoom: f32,
    pan: [f32; 2],
    dims: [usize; 2],
    unit: f32,
    #[serde(default)]
    pitch: Option<[f32; 3]>,
}
pub(super) fn move_section(s: &mut Slice, ab: &mut Option<[usize; 4]>, old: &Die, new: &Die) {
    if old.axes() != new.axes() {
        return;
    }
    let delta: [isize; 2] = std::array::from_fn(|i| {
        ((old.origin[i] - new.origin[i]) / crate::grid::ticks(old.axes()[i]).max(1) as i64) as isize
    });
    let dims = [new.w, new.d];
    if s.axis < 2 {
        s.pos = s
            .pos
            .saturating_add_signed(delta[s.axis])
            .min(dims[s.axis].saturating_sub(1));
    }
    if let Some(line) = ab {
        for (i, x) in line.iter_mut().enumerate() {
            if let Some(n) = x
                .checked_add_signed(delta[i % 2])
                .filter(|n| *n < dims[i % 2])
            {
                *x = n;
            } else {
                *ab = None;
                return;
            }
        }
    }
}
pub(super) fn move_bookmarks(p: &mut Project, new: &Die) {
    if new == &p.die {
        return;
    }
    let Some(value) = p.extra.get_mut("nativeBookmarks") else {
        return;
    };
    let Ok(mut marks) = serde_json::from_value::<Vec<Bookmark>>(value.clone()) else {
        return;
    };
    for m in &mut marks {
        if m.dims == [p.die.w, p.die.d] && m.pitch.unwrap_or([m.unit; 3]) == new.axes() {
            move_section(&mut m.s, &mut m.ab, &p.die, new);
            m.dims = [new.w, new.d];
        }
    }
    *value = serde_json::json!(marks);
}
#[derive(Default)]
pub(super) struct Review {
    pub dims: Option<(usize, usize, [f32; 3])>,
    pub marker: Option<[usize; 3]>,
    pub box_xy: Option<[usize; 4]>,
    pub box_mode: bool,
    pub start: Option<[usize; 2]>,
}
impl Review {
    pub fn dimensions_changed(&mut self) {
        *self = Self::default();
    }
    pub fn clear(&mut self) {
        self.marker = None;
    }
}
impl Studio {
    pub(super) fn view_tools(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.review.box_mode, "3D 영역 지정")
                .on_hover_text("아래 평면도에서 대각선의 두 점을 선택합니다")
                .clicked()
            {
                self.review.box_mode = !self.review.box_mode;
                self.review.start = None;
                self.anchor = None;
            }
            if self.review.box_xy.is_some() && ui.link("전체 복원").clicked() {
                self.review.box_xy = None;
                self.cam = Camera::default();
            }
        });
    }
}

#[test]
fn section_stays_in_place_during_growth_and_undo() {
    let p = Project::automatic_example(0);
    let d = p.die.expanded([5, 9, 0, 0]).unwrap();
    let mut s = Slice {
        axis: 1,
        pos: 12,
        ..Default::default()
    };
    let mut ab = Some([0, 2, 12, 30]);
    move_section(&mut s, &mut ab, &p.die, &d);
    assert_eq!((s.pos, ab), (21, Some([5, 11, 17, 39])));
    move_section(&mut s, &mut ab, &d, &p.die);
    assert_eq!((s.pos, ab), (12, Some([0, 2, 12, 30])));
}
impl Studio {
    pub(super) fn focus_location(&mut self, xyz: [usize; 3], v: &Volume) {
        self.review.marker = Some(xyz);
        self.review.box_xy = None;
        self.mode = 0;
        self.set_line(None);
        self.slice.axis = 1;
        self.slice.pos = xyz[1].min(v.d - 1);
        self.slice.cut = true;
        self.cam = Camera::default();
        self.section_pan = Vec2::ZERO;
        self.section_zoom = 1.;
    }
}
