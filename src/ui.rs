use crate::inspect::Plane;
#[path = "analysis_tools.rs"]
mod analysis_tools;
#[path = "appearance.rs"]
mod appearance;
#[path = "experiment.rs"]
mod experiment;
#[path = "lab.rs"]
mod lab;
#[path = "library.rs"]
mod library;
#[path = "targets.rs"]
mod targets;
#[path = "viewport.rs"]
mod viewport;
const WARN: Color32 = Color32::from_rgb(197, 66, 30);
#[path = "apertures.rs"]
mod apertures;
#[path = "batch.rs"]
mod batch;
#[path = "calibrate.rs"]
mod calibrate;
#[path = "composer.rs"]
mod composer;
#[path = "conditions.rs"]
mod conditions;
#[path = "design.rs"]
mod design;
#[path = "direct.rs"]
mod direct;
#[path = "documents.rs"]
mod documents;
#[path = "editor.rs"]
mod editor;
#[path = "focus.rs"]
mod focus;
#[path = "live.rs"]
mod live;
#[path = "margins.rs"]
mod margins;
#[path = "materials.rs"]
mod materials;
#[path = "metrics.rs"]
mod metrics;
#[path = "outcome.rs"]
mod outcome;
#[path = "probe.rs"]
mod probe;
#[path = "quick.rs"]
mod quick;
#[path = "review.rs"]
mod review;
#[path = "sequence.rs"]
mod sequence;
#[path = "sweep.rs"]
mod sweep;
#[path = "tools.rs"]
mod tools;
#[path = "views.rs"]
mod views;
use crate::{
    engine::{Engine, Volume},
    model::*,
    platform::dialog,
    render::{self, color, Camera, Mesh, Slice},
};
use egui::*;
use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
const BLUE: Color32 = Color32::from_rgb(0, 111, 242);
const INK: Color32 = Color32::from_rgb(29, 35, 48);
const MUTED: Color32 = Color32::from_rgb(103, 114, 134);
const LINE: Color32 = Color32::from_rgb(222, 227, 235);
const SOFT: Color32 = Color32::from_rgb(241, 244, 249);
const PALE: Color32 = Color32::from_rgb(226, 239, 255);
const WHITE: Color32 = Color32::WHITE;
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Strong".into()))
}
fn title(t: impl Into<String>) -> RichText {
    RichText::new(t).font(bold(15.)).color(INK)
}
fn sub(t: impl Into<String>) -> RichText {
    RichText::new(t).color(MUTED).size(12.)
}
fn txt(
    p: &Painter,
    pos: Pos2,
    align: Align2,
    t: impl ToString,
    size: f32,
    strong: bool,
    c: Color32,
) {
    p.text(
        pos,
        align,
        t,
        if strong {
            bold(size)
        } else {
            FontId::proportional(size)
        },
        c,
    );
}
fn line(p: &Painter, a: Pos2, b: Pos2, c: Color32) {
    p.line_segment([a, b], Stroke::new(1., c));
}
fn button(ui: &mut Ui, t: &str, primary: bool) -> Response {
    ui.add(
        Button::new(
            RichText::new(t)
                .color(if primary { WHITE } else { INK })
                .font(bold(13.)),
        )
        .min_size(vec2(0., 30.))
        .corner_radius(8)
        .fill(if primary { BLUE } else { SOFT })
        .stroke(Stroke::NONE),
    )
}
fn segment(ui: &mut Ui, items: &[&str], selected: &mut usize, width: f32) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(width * items.len() as f32 + 6., 32.), Sense::hover());
    ui.painter().rect_filled(rect, 10, SOFT);
    for (i, t) in items.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + vec2(3. + i as f32 * width, 3.), vec2(width, 26.));
        let resp = ui
            .interact(
                r,
                ui.id()
                    .with((rect.left().to_bits(), rect.top().to_bits(), i)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            *selected = i
        }
        let on = i == *selected;
        if on {
            ui.painter()
                .rect(r, 7, WHITE, Stroke::new(1., LINE), StrokeKind::Outside);
        }
        txt(
            ui.painter(),
            r.center(),
            Align2::CENTER_CENTER,
            t,
            13.,
            on,
            if on {
                INK
            } else if resp.hovered() {
                BLUE
            } else {
                MUTED
            },
        )
    }
}
// Reserve the full hover width so the scrollbar never intercepts edge controls.
fn panel_scroll(ui: &mut Ui) {
    ui.spacing_mut().scroll = egui::style::ScrollStyle {
        floating_allocated_width: 10.,
        bar_width: 7.,
        floating_width: 4.,
        dormant_handle_opacity: 0.2,
        active_handle_opacity: 0.28,
        interact_handle_opacity: 0.48,
        ..egui::style::ScrollStyle::floating()
    };
}
fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    for (name, data) in [
        (
            "Regular",
            include_bytes!("../assets/Regular.otf").as_slice(),
        ),
        ("Bold", include_bytes!("../assets/Bold.otf").as_slice()),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "Regular".into());
    let mut family = fonts.families[&FontFamily::Proportional].clone();
    family.insert(0, "Bold".into());
    fonts
        .families
        .insert(FontFamily::Name("Strong".into()), family);
    ctx.set_fonts(fonts);
    let mut s = Style {
        visuals: Visuals::light(),
        ..Default::default()
    };
    s.spacing.item_spacing = vec2(8., 8.);
    s.spacing.button_padding = vec2(10., 5.);
    s.spacing.interact_size = vec2(30., 27.);
    s.visuals.override_text_color = Some(INK);
    s.visuals.widgets.inactive.weak_bg_fill = SOFT;
    s.visuals.widgets.inactive.bg_fill = SOFT;
    s.visuals.widgets.inactive.bg_stroke = Stroke::new(1., LINE);
    s.visuals.widgets.hovered.weak_bg_fill = PALE;
    s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
    s.visuals.selection.bg_fill = PALE;
    s.visuals.selection.stroke = Stroke::new(1., BLUE);
    s.visuals.window_fill = WHITE;
    s.visuals.panel_fill = WHITE;
    s.visuals.window_corner_radius = 12.into();
    s.visuals.extreme_bg_color = SOFT;
    for t in [TextStyle::Body, TextStyle::Button] {
        s.text_styles.insert(t, FontId::proportional(13.));
    }
    ctx.set_style(s)
}
type Computed = Result<Arc<Volume>, String>;
struct Analysis {
    targets: Vec<targets::Row>,
    report: metrics::Report,
    costs: Vec<Option<crate::engine::StageCost>>,
    cache_bytes: usize,
    impact: Option<Arc<Volume>>,
    removed: Option<Arc<Volume>>,
    added: Option<Arc<Volume>>,
    effect: Option<live::Effect>,
    outcome: outcome::Outcome,
    trace: Option<Result<usize, String>>,
}
type Reply = (u64, Computed, f32, Option<Computed>, Analysis);
type Snapshot = (Project, usize);
enum Action {
    Restore(Project),
    File(Project, PathBuf, Option<Vec<u8>>),
    Load(Project),
    Exit,
}
type SectionKey = (Plane, bool, Vec2, Vec2, f32, [usize; 2]);
struct Job {
    rules: metrics::Rules,
    id: u64,
    project: Project,
    end: usize,
    focus: Option<focus::Target>,
    compare: bool,
    trace: Option<[usize; 3]>,
}
type Inbox = Arc<Mutex<Option<Job>>>;
struct Workspace {
    targets: Vec<targets::Row>,
    notes: Vec<String>,
    contact: Option<([u8; 2], crate::metrology::Area)>,
    costs: Vec<Option<crate::engine::StageCost>>,
    cache_bytes: usize,
    full: Option<Mesh>,
    motion_scale: f32,
    last_draw: f32,
    quad: [Option<(Slice, TextureHandle)>; 3],
    impact: Option<Arc<Volume>>,
    removed: Option<Arc<Volume>>,
    added: Option<Arc<Volume>>,
    part: usize,
    v: Arc<Volume>,
    stats: [u64; MATERIAL_CAP],
    effect: Option<(bool, String)>,
    outcome: outcome::Outcome,
    previous_top: Option<f32>,
    mesh: Option<(Slice, Mesh)>,
    frame: Option<(Camera, bool, render::Frame, TextureHandle)>,
    section: Option<(SectionKey, TextureHandle)>,
    comparisons: [Option<(Plane, TextureHandle)>; 4],
}
pub struct Studio {
    layout: appearance::LayoutPrefs,
    persisted: appearance::LayoutPrefs,
    tools: analysis_tools::Tools,
    library: library::Library,
    lab: lab::Lab,
    direct: direct::Direct,
    docs: documents::Documents,
    search: quick::Search,
    probe: Option<[usize; 3]>,
    reveal_layer: bool,
    pending_cut: Option<(usize, [usize; 2])>,
    grid_state: Die,
    review: review::Review,
    batch: batch::Batch,
    design: Option<design::Panel>,
    sweep: Option<sweep::Sweep>,
    margins: Option<margins::Margins>,
    cal: Option<calibrate::Overlay>,
    smooth: bool,
    sequence: sequence::Sequence,
    tab: usize,
    opacity: [u8; MATERIAL_CAP],
    ab: Option<[usize; 4]>,
    anchor: Option<[usize; 2]>,
    reference: Option<(Arc<Volume>, String)>,
    report: Vec<String>,
    inspection_mask: usize,
    target: f32,
    roi: [usize; 4],
    detail: [f32; 3],
    focus: focus::Focus,
    backup: Option<Instant>,
    recovered: bool,
    p: Project,
    index: usize,
    saved: Project,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Instant,
    view: Option<Workspace>,
    gen: u64,
    ticket: crate::runtime::Ticket,
    monitor: crate::runtime::Monitor,
    tx: mpsc::SyncSender<()>,
    inbox: Inbox,
    last_size: Vec2,
    rx: mpsc::Receiver<Reply>,
    pending: bool,
    ms: f32,
    error: String,
    toast: Option<(Instant, String)>,
    mode: usize,
    slice: Slice,
    cam: Camera,
    scroll_to: bool,
    play: Option<Instant>,
    points: Vec<[f32; 2]>,
    point_cells: [[usize; 2]; 2],
    section_zoom: f32,
    section_pan: Vec2,
    material_dialog: Option<materials::Dialog>,
    picked: Option<([usize; 3], u8)>,
    composer: Option<composer::Composer>,
    mask: Option<usize>,
    editor: Option<editor::Editor>,
    split: f32,
    grid: bool,
    confirm: Option<Action>,
    pub limited: bool,
    pub exit: bool,
    pub capture: Option<PathBuf>,
    help: bool,
}
impl Studio {
    pub fn new(ctx: &Context) -> Self {
        style(ctx);
        let (tx, jobs) = mpsc::sync_channel(1);
        let inbox: Inbox = Arc::default();
        let next = inbox.clone();
        let ticket: crate::runtime::Ticket = Arc::default();
        let signal = ticket.clone();
        let (out, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let mut engine = Engine::default();
            let mut local = Engine::default();
            while jobs.recv().is_ok() {
                let Some(job) = next.lock().unwrap().take() else {
                    continue;
                };
                let start = Instant::now();
                crate::runtime::begin(signal.clone(), job.id);
                let targets = targets::evaluate(&mut engine, &job.project, job.end);
                let result = engine.run(&job.project, job.end);
                let effect = result.as_ref().ok().and_then(|v| {
                    if job.end == 0 || (!job.compare && !live::affordable(&job.project)) {
                        return None;
                    }
                    let prev = engine.run(&job.project, job.end - 1).ok()?;
                    Some(live::Effect::measure(&job.project, job.end, prev, v))
                });
                let outcome = effect
                    .as_ref()
                    .zip(result.as_ref().ok())
                    .map(|(e, v)| outcome::Outcome::measure(&job.project, job.end, &e.previous, v))
                    .unwrap_or_default();
                let report = result
                    .as_ref()
                    .ok()
                    .map(|v| {
                        job.rules
                            .check(v, &outcome, effect.is_some() && v.ids.len() <= 1_048_576)
                    })
                    .unwrap_or_default();
                let added = if job.compare && job.project.die.w * job.project.die.d <= 1_048_576 {
                    effect
                        .as_ref()
                        .filter(|e| e.changed)
                        .and_then(|e| live::additions(&e.previous, result.as_ref().ok()?))
                } else {
                    None
                };
                let removed = if job.compare && job.project.die.w * job.project.die.d <= 1_048_576 {
                    effect
                        .as_ref()
                        .filter(|e| e.changed)
                        .and_then(|e| live::additions(result.as_ref().ok()?, &e.previous))
                } else {
                    None
                };
                let impact = if job.compare && (added.is_some() || removed.is_some()) {
                    effect
                        .as_ref()
                        .and_then(|e| live::delta(&e.previous, result.as_ref().ok()?, true))
                } else {
                    None
                };
                let trace = job
                    .trace
                    .map(|xyz| Volume::last_change(&job.project, job.end, xyz));
                let detail = if let Some((roi, axes)) = job.focus {
                    result.as_ref().ok().map(|_| {
                        job.project
                            .region_xyz(roi, axes)
                            .and_then(|q| local.run(&q, job.end))
                    })
                } else {
                    local = Engine::default();
                    None
                };
                if out
                    .send((
                        job.id,
                        result,
                        start.elapsed().as_secs_f32() * 1000.,
                        detail,
                        Analysis {
                            targets,
                            report,
                            costs: engine.costs.clone(),
                            cache_bytes: engine.cached_bytes(),
                            outcome,
                            effect,
                            trace,
                            impact,
                            removed,
                            added,
                        },
                    ))
                    .is_err()
                {
                    break;
                }
                wake.request_repaint()
            }
        });
        let mut p: Project = serde_json::from_str(include_str!("../examples/Physics-Etch.json"))
            .expect("physics example");
        let mid = p.die.d / 2;
        crate::recovery::identify(&mut p);
        let layout = appearance::LayoutPrefs::load(ctx);
        let mut a = Self {
            layout,
            persisted: layout,
            tools: Default::default(),
            library: library::Library::load(),
            lab: Default::default(),
            direct: Default::default(),
            index: p.steps.len() - 1,
            review: Default::default(),
            batch: Default::default(),
            sequence: Default::default(),
            tab: 0,
            opacity: [100; MATERIAL_CAP],
            ab: None,
            anchor: None,
            reference: None,
            report: vec![],
            inspection_mask: 0,
            target: p.steps[0].nm,
            roi: [0, 0, p.die.w, p.die.d],
            detail: p.die.axes(),
            focus: Default::default(),
            backup: None,
            recovered: false,
            docs: documents::Documents::load(),
            search: Default::default(),
            probe: None,
            design: None,
            sweep: None,
            margins: None,
            cal: None,
            smooth: true,
            reveal_layer: false,
            pending_cut: None,
            grid_state: p.die.clone(),
            saved: p.clone(),
            p,
            undo: vec![],
            redo: vec![],
            last_edit: Instant::now(),
            view: None,
            gen: 0,
            ticket,
            monitor: Default::default(),
            inbox,
            last_size: Vec2::ZERO,
            tx,
            rx,
            pending: false,
            ms: 0.,
            error: String::new(),
            toast: None,
            mode: layout.mode,
            slice: Slice {
                axis: 1,
                pos: mid,
                cut: true,
                hidden: 0,
            },
            cam: Camera::default(),
            scroll_to: true,
            play: None,
            points: vec![],
            point_cells: [[0; 2]; 2],
            section_zoom: 1.,
            section_pan: Vec2::ZERO,
            material_dialog: None,
            picked: None,
            composer: None,
            mask: None,
            editor: None,
            split: layout.split,
            grid: false,
            confirm: None,
            limited: false,
            exit: false,
            capture: None,
            help: false,
        };
        if crate::recovery::path().is_some_and(|p| p.is_file()) {
            a.message(Ok("프로젝트 메뉴에서 자동 저장본을 열 수 있습니다".into()))
        }
        a.run();
        a
    }
    fn run(&mut self) {
        self.tools.invalidate();
        let old = std::mem::replace(&mut self.grid_state, self.p.die.clone());
        if old.origin != self.p.die.origin
            || old.axes() != self.p.die.axes()
            || (old.w, old.d) != (self.p.die.w, self.p.die.d)
        {
            self.probe = None;
            review::move_section(&mut self.slice, &mut self.ab, &old, &self.p.die);
            self.anchor = None;
            self.view = None;
            self.reference = None;
            self.review.dimensions_changed();
            self.focus = Default::default();
        }
        self.report.clear();
        self.review.clear();
        if self.reference.as_ref().is_some_and(|(v, _)| {
            v.w != self.p.die.w || v.d != self.p.die.d || v.pitch != self.p.die.axes()
        }) {
            self.reference = None;
        }
        if self
            .ab
            .is_some_and(|[a, b, c, d]| a.max(c) >= self.p.die.w || b.max(d) >= self.p.die.d)
        {
            self.ab = None;
        }
        self.lab.cancel_run();
        self.gen += 1;
        self.ticket
            .store(self.gen, std::sync::atomic::Ordering::Relaxed);
        self.pending = true;
        self.error.clear();
        if self.p.validate().is_ok() && self.p.estimate().risk_16gb {
            self.message(Ok(
                "메모리 주의 · 적층 조합에 따라 16 GB 초과 가능 · ROI 축소 권장".into(),
            ));
        }
        self.points.clear();
        self.focus.refresh(&self.p);
        let end = self.end();
        let trace = self.sequence.trace.take();
        *self.inbox.lock().unwrap() = Some(Job {
            rules: metrics::Rules {
                nets: self.review.nets.clone(),
                electrodes: self.review.electrodes,
                film: self.review.integrated.then_some((
                    if self.review.material == 0 {
                        2
                    } else {
                        self.review.material as u8
                    },
                    self.review.limit,
                )),
                pair: self.review.pair,
            },
            id: self.gen,
            project: self.p.clone(),
            end,
            focus: self.focus.target,
            compare: self.sequence.mode == 2,
            trace,
        });
        if let Err(mpsc::TrySendError::Disconnected(())) = self.tx.try_send(()) {
            self.error = "계산 스레드 종료".into();
            self.pending = false
        }
    }
    fn dirty(&self) -> bool {
        self.recovered || self.p != self.saved
    }
    fn request(&mut self, action: Action) {
        if self.dirty() {
            self.confirm = Some(action)
        } else {
            self.apply(action)
        }
    }
    fn apply(&mut self, action: Action) {
        match action {
            Action::Exit => self.exit = true,
            Action::Restore(p) => {
                self.apply(Action::Load(p));
                self.recovered = true;
            }
            Action::File(p, path, original) => {
                self.apply(Action::Load(p));
                self.docs.opened(path, original);
            }
            Action::Load(mut p) => {
                self.lab = Default::default();
                self.docs.current = None;
                self.search = Default::default();
                self.probe = None;
                self.pending_cut = None;
                self.grid_state = p.die.clone();
                self.focus = Default::default();
                crate::recovery::identify(&mut p);
                self.batch = Default::default();
                self.direct = Default::default();
                self.sequence = Default::default();
                self.index = p.steps.len() - 1;
                self.slice = Slice {
                    axis: 1,
                    pos: if p.name == EXAMPLES[8] {
                        7 * p.die.d / 16
                    } else if p.name.starts_with("NAND ")
                        && p.name.ends_with(" · 2048² XY")
                        && p.die.d > 896
                    {
                        896
                    } else {
                        p.die.d / 2
                    },
                    cut: true,
                    hidden: 0,
                };
                self.review = Default::default();
                self.margins = None;
                self.cal = None;
                self.smooth = p.extra.contains_key("nativeIsolation")
                    || p.steps.iter().any(|s| s.physics() > 0);
                if let Some([a, b, f]) = p
                    .extra
                    .get("nativeIsolation")
                    .and_then(|x| serde_json::from_value::<[u8; 3]>(x.clone()).ok())
                    .or_else(|| (p.name == "첫 DRAM · 기본형 1T1C").then_some([5, 7, 4]))
                    .filter(|ids| {
                        ids.iter()
                            .all(|&m| m > 0 && (m as usize) < p.materials.len())
                    })
                {
                    self.review.electrodes = Some([a, b]);
                    self.review.material = f as usize;
                    self.review.integrated = true;
                    self.review.limit = p.die.axes()[2];
                    self.review.pair = Some([a, f]);
                }
                self.tab = 0;
                self.ab = None;
                self.anchor = None;
                self.reference = None;
                self.opacity = [100; MATERIAL_CAP];
                self.inspection_mask = 0;
                self.target = p.steps[0].nm;
                self.backup = None;
                self.recovered = false;
                self.p = p;
                self.saved = self.p.clone();
                self.cam = Camera::default();
                self.section_pan = Vec2::ZERO;
                self.section_zoom = 1.;
                self.play = None;
                self.mask = None;
                self.grid = false;
                self.editor = None;
                self.help = false;
                self.material_dialog = None;
                self.composer = None;
                self.scroll_to = true;
                self.undo.clear();
                self.redo.clear();
                self.view = None;
                self.run()
            }
        }
    }
    pub fn close(&mut self) {
        if self.mask.is_some() || self.drawing_new_step() {
            self.message(Err("마스크 편집을 마친 뒤 창을 닫으세요".into()));
            return;
        }
        self.request(Action::Exit)
    }
    pub fn open(&mut self, path: PathBuf) {
        if self.mask.is_some() || self.drawing_new_step() {
            self.message(Err("먼저 마스크 편집을 마치세요".into()));
            return;
        }
        if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("gds"))
        {
            let old = self.p.clone();
            self.import_gds(path);
            if self.p != old {
                self.backup = Some(Instant::now());
                self.undo.push((old, self.index));
                if self.undo.len() > 40 {
                    self.undo.remove(0);
                }
                self.redo.clear();
                self.run()
            }
            return;
        }
        let read = || -> Result<_, String> {
            if path.metadata().map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024 {
                return Err("16 MiB 이하 JSON만 열 수 있습니다".into());
            }
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let mut p: Project = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let original = p
                .extra
                .get("nativeId")
                .and_then(|v| v.as_u64())
                .map(|_| bytes);
            p.extra.remove("editorIndex");
            crate::recovery::identify_file(&mut p, &path);
            p.validate()?;
            Ok((p, original))
        };
        match read() {
            Ok((p, original)) => self.request(if crate::recovery::is_backup(&path) {
                Action::Restore(p)
            } else {
                Action::File(p, path, original)
            }),
            Err(e) => self.message(Err(e)),
        }
    }
    fn import_gds(&mut self, path: PathBuf) {
        let result = || -> Result<_, String> {
            if path.metadata().map_err(|e| e.to_string())?.len() > 8 * 1024 * 1024 {
                return Err("GDS 한도 8 MiB".into());
            }
            let (die, masks, [x, y]) = crate::gds::decode(
                &std::fs::read(&path).map_err(|e| e.to_string())?,
                &self.p.die,
            )?;
            let mut p = self.p.clone();
            let n = masks.len();
            let delta = std::array::from_fn(|i| {
                (p.die.origin[i] - die.origin[i]) as usize / crate::grid::ticks(die.unit)
            });
            for m in &mut p.masks {
                m.shift(delta);
            }
            review::move_bookmarks(&mut p, &die);
            p.die = die;
            p.die.fit_reserve();
            p.masks.extend(masks);
            p.validate()?;
            Ok((
                p,
                format!("마스크 {n}개 추가 · GDS 이동 X {x:.2}, Y {y:.2} nm"),
            ))
        };
        match result() {
            Ok((p, msg)) => {
                self.p = p;
                self.message(Ok(msg))
            }
            Err(e) => self.message(Err(e)),
        }
    }
    pub fn message(&mut self, result: Result<String, String>) {
        self.toast = Some((
            Instant::now(),
            result.unwrap_or_else(|e| format!("오류 · {e}")),
        ))
    }
    fn history(&mut self, redo: bool) {
        let (a, b) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some((p, i)) = a.pop() {
            b.push((std::mem::replace(&mut self.p, p), self.index));
            self.pending_cut = None;
            self.index = i;
            self.batch.selected.clear();
            self.backup = Some(Instant::now());
            self.scroll_to = true;
            self.mask = None;
            self.editor = None;
            self.play = None;
            self.run()
        }
    }
    fn jump(&mut self, i: usize) {
        self.pending_cut = None;
        self.index = i.min(self.p.steps.len() - 1);
        self.scroll_to = true;
    }
    pub fn show(&mut self, ctx: &Context) {
        if self.last_size != ctx.screen_rect().size() {
            self.last_size = ctx.screen_rect().size();
            self.scroll_to = true;
        }
        while let Ok((id, result, ms, detail, analysis)) = self.rx.try_recv() {
            if id != self.gen {
                continue;
            }
            self.pending = false;
            self.ms = ms;
            if self.focus.target.is_some() {
                self.focus.data = detail;
            }
            match result {
                Ok(v) => {
                    let peak = (v.peak * crate::grid::ticks(v.unit)) as f32 / 10.;
                    if self.p.die.auto && peak > self.p.die.max_z {
                        let clean = !self.dirty();
                        self.p.die.max_z = peak;
                        if clean {
                            self.saved.die.max_z = peak;
                        } else {
                            self.backup = Some(Instant::now());
                        }
                        self.message(Ok(format!("높이 자동 확장 · {peak} nm")));
                    }
                    self.slice.pos = self.slice.pos.min(self.slice.dims(&v)[self.slice.axis] - 1);
                    let dims = (v.w, v.d, v.pitch);
                    if self.review.dims.is_some_and(|old| old != dims) {
                        self.review.dimensions_changed();
                    }
                    self.review.dims = Some(dims);
                    if let Some((axis, [x, y])) = self
                        .pending_cut
                        .take()
                        .filter(|(_, xy)| xy[0] < v.w && xy[1] < v.d)
                    {
                        self.through(axis, [x, y, v.col(x, y).len().saturating_sub(1)]);
                        self.reveal_layer = true;
                    }
                    if self.review.integrated {
                        self.review.findings = analysis.report.findings;
                    } else if self.review.auto {
                        self.review.findings = crate::audit::wiring(&v, &self.review.nets);
                    }
                    let mesh = self.view.as_ref().and_then(|old| {
                        let (s, m) = old.mesh.as_ref()?;
                        if old.part != 0
                            || m.ray
                            || v.w != old.v.w
                            || v.d != old.v.d
                            || s.pos >= s.dims(&v)[s.axis]
                            || self.review.box_xy.is_some()
                            || self.ab.is_some()
                        {
                            return None;
                        }
                        Mesh::update(&v, *s, self.opacity, None, None, Some((&old.v, m)))
                            .ok()
                            .map(|m| (*s, m))
                    });
                    let effect = analysis.effect.as_ref().map(|e| (e.changed, e.label()));
                    let previous_top = analysis
                        .effect
                        .as_ref()
                        .map(|e| e.previous.coordinate(2, e.previous.height()));
                    if self.sequence.mode == 2 {
                        self.reference = analysis.effect.map(|e| {
                            (
                                e.previous,
                                format!("{}  {}", self.index, self.p.steps[self.index - 1].name),
                            )
                        });
                    }
                    if let Some((xyz, axis)) = self.lab.locate.take() {
                        self.focus_location(xyz, &v);
                        self.through(axis, xyz);
                    } else if let Some(xyz) =
                        self.lab.track(self.end(), &analysis.targets, self.probe)
                    {
                        self.probe = Some(xyz);
                        self.review.marker = Some(xyz);
                        if self.slice.axis < 2 {
                            self.slice.pos = xyz[self.slice.axis];
                        }
                    }
                    self.view = Some(Workspace {
                        targets: analysis.targets,
                        notes: analysis.report.notes,
                        contact: analysis.report.contact,
                        costs: analysis.costs,
                        cache_bytes: analysis.cache_bytes,
                        full: None,
                        motion_scale: 1.,
                        last_draw: 0.,
                        quad: Default::default(),
                        outcome: analysis.outcome,
                        added: analysis.added,
                        part: 0,
                        impact: analysis.impact,
                        removed: analysis.removed,
                        previous_top,
                        effect,
                        stats: v.stats(),
                        v,
                        mesh,
                        frame: None,
                        section: None,
                        comparisons: Default::default(),
                    });
                    if let Some(found) = analysis.trace {
                        match found {
                            Ok(i) => {
                                let end = self.end();
                                self.jump(i);
                                self.tab = 0;
                                self.batch.selected.clear();
                                if end == self.p.steps.len() - 1 {
                                    self.sequence.mode = 1;
                                    self.reference = None;
                                } else if end != i {
                                    self.run();
                                }
                                self.message(Ok(format!(
                                    "이 위치의 재료 변경 · {}단계 {}",
                                    i + 1,
                                    self.p.steps[i].name
                                )));
                            }
                            Err(e) => self.message(Err(e)),
                        }
                    }
                }
                Err(e) => {
                    self.pending_cut = None;
                    self.error = e;
                    self.view = None;
                    self.play = None
                }
            }
        }
        let modal = self.direct.busy()
            || self.margins.is_some()
            || self.cal.is_some()
            || self.design.is_some()
            || self.sweep.is_some()
            || self.material_dialog.is_some()
            || self.search.open
            || self.batch.open
            || self.mask.is_some()
            || self.composer.is_some()
            || self.picked.is_some()
            || ctx.memory(|m| m.any_popup_open())
            || self.grid
            || self.help
            || self.confirm.is_some();
        if !modal {
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::S)) {
                self.save_as(ctx.input(|i| i.modifiers.shift));
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::O)) {
                if let Some(path) = dialog(None, "json") {
                    self.open(path)
                }
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Z))
                && !ctx.wants_keyboard_input()
            {
                self.history(ctx.input(|i| i.modifiers.shift))
            }
        }
        let old_display = self.sequence.mode;
        let before = (self.p.clone(), self.index);
        let generation = self.gen;
        let dark = self.layout.dark;
        self.header(ctx);
        if self.layout.dark != dark {
            if let Some(ws) = &mut self.view {
                ws.frame = None;
            }
        }
        let old_slice = self.slice;
        if !modal && !ctx.wants_keyboard_input() && !self.search.open {
            if ctx
                .input(|i| i.modifiers.command && (i.key_pressed(Key::K) || i.key_pressed(Key::F)))
            {
                self.open_search(ctx.input(|i| i.key_pressed(Key::F)));
            } else {
                self.quick_keys(ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                self.jump(self.index.saturating_sub(1))
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                self.jump(self.index + 1)
            }
            if ctx.input(|i| i.key_pressed(Key::Space)) {
                self.toggle_play()
            }
        }
        if let Some(since) = self.play {
            if !modal
                && !self.pending
                && since.elapsed().as_millis() >= [520, 1000, 190][self.tools.speed]
            {
                if self.index + 1 == self.p.steps.len() {
                    self.play = None
                } else {
                    self.jump(self.index + 1);
                    self.play = Some(Instant::now())
                }
            }
            ctx.request_repaint_after(Duration::from_millis(40))
        }
        self.footer(ctx);
        self.timeline(ctx);
        self.inspector(ctx);
        CentralPanel::default()
            .frame(egui::Frame::NONE.fill(WHITE))
            .show(ctx, |ui| self.center(ui));
        if self.lab.open
            && before.0 == self.p
            && before.1 == self.index
            && self.mask.is_none()
            && self.composer.is_none()
            && self.design.is_none()
        {
            self.lab_window(ctx);
        }
        self.picked_dialog(ctx);
        self.design_dialog(ctx);
        self.sweep_dialog(ctx);
        self.margin_dialog(ctx);
        self.cal_dialog(ctx);
        self.batch_dialog(ctx);
        self.direct_dialog(ctx);
        self.comparisons(ctx);
        self.focus_window(ctx);
        if let Some(d) = &mut self.material_dialog {
            if d.show(
                ctx,
                &mut self.p.materials,
                &mut self.p.steps[self.index],
                &mut self.library,
            ) {
                self.material_dialog = None;
            }
        } else if self.search.open {
            self.search_dialog(ctx);
        } else {
            self.dialogs(ctx);
        }
        if generation == self.gen
            && (before.0 != self.p
                || before.1 != self.index && self.sequence.mode != 1
                || old_display != self.sequence.mode
                || self.sequence.trace.is_some())
        {
            if before.0 != self.p {
                if before.0.steps.len() != self.p.steps.len() {
                    self.batch.selected.clear();
                }
                let now = Instant::now();
                if self.undo.is_empty()
                    || std::mem::take(&mut self.sequence.moved)
                    || before.1 != self.index
                    || now.duration_since(self.last_edit) > Duration::from_millis(350)
                    || before.0.steps.len() != self.p.steps.len()
                    || before.0.materials != self.p.materials
                    || before.0.die != self.p.die
                    || before.0.masks.len() != self.p.masks.len()
                {
                    self.undo.push(before);
                    if self.undo.len() > 40 {
                        self.undo.remove(0);
                    }
                }
                self.last_edit = now;
                self.backup = Some(now);
                self.redo.clear();
                self.play = None;
            }
            self.run();
            ctx.request_repaint()
        }
        self.persist_layout(ctx);
        self.sequence.moved = false;
        if let Some(t) = self.backup {
            if t.elapsed() >= Duration::from_millis(900) {
                self.backup = None;
                if self.dirty() && self.p.validate().is_ok() {
                    if let Err(e) = crate::recovery::write(&self.p) {
                        self.message(Err(e))
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(250))
            }
        }
        if self.slice != old_slice
            && (self.slice.axis != old_slice.axis || self.slice.pos != old_slice.pos)
        {
            self.points.clear();
            self.report.clear();
            ctx.request_repaint()
        }
        if self.pending {
            ctx.request_repaint_after(Duration::from_millis(40))
        }
        if let Some((start, message)) = &self.toast {
            if start.elapsed().as_secs() < 5 {
                Area::new("toast".into())
                    .order(Order::Tooltip)
                    .anchor(Align2::CENTER_BOTTOM, [0., -45.])
                    .show(ctx, |ui| {
                        Frame::NONE
                            .fill(INK)
                            .corner_radius(12)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.set_max_width(640.);
                                ui.colored_label(WHITE, message);
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(300))
            }
        }
    }
    fn header(&mut self, ctx: &Context) {
        TopBottomPanel::top("header")
            .exact_height(66.)
            .frame(
                Frame::NONE
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(18, 0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let compact = ctx.screen_rect().width() < 1190.;
                    if compact {
                        ui.spacing_mut().button_padding.x = 6.;
                        ui.spacing_mut().item_spacing.x = 5.;
                    }
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(36.), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(r, 10, BLUE);
                    for j in (0..3).rev() {
                        let c = r.center() + vec2(0., j as f32 * 5. - 5.);
                        p.add(Shape::convex_polygon(
                            vec![
                                c - vec2(12., 0.),
                                c - vec2(0., 6.),
                                c + vec2(12., 0.),
                                c + vec2(0., 6.),
                            ],
                            WHITE.gamma_multiply(1. - 0.26 * j as f32),
                            Stroke::NONE,
                        ));
                    }
                    if !compact {
                        ui.label(RichText::new("NanoFab").font(bold(19.)));
                    }
                    ui.add_space(6.);
                    ui.menu_button("프로젝트", |ui| {
                        ui.checkbox(&mut self.layout.dark, "다크 모드");
                        ui.checkbox(&mut self.layout.focus, "양쪽 패널 숨기기    F11");
                        ui.separator();
                        if ui.button("열기    Ctrl+O").clicked() {
                            ui.close_menu();
                            if let Some(path) = dialog(None, "json") {
                                self.open(path)
                            }
                        }
                        if ui.button("저장    Ctrl+S").clicked() {
                            ui.close_menu();
                            self.save();
                        }
                        if ui.button("다른 이름으로 저장    Ctrl+Shift+S").clicked() {
                            ui.close_menu();
                            self.save_as(true);
                        }
                        if ui.button("재료 추가 · 관리").clicked() {
                            ui.close_menu();
                            self.material_dialog = Some(materials::Dialog::new(&self.p.materials));
                        }
                        self.recent_menu(ui);
                        if let Some(path) = crate::recovery::path().filter(|p| p.is_file()) {
                            if ui.button("자동 저장본 복구").clicked() {
                                ui.close_menu();
                                self.open(path)
                            }
                        }
                        ui.menu_button("이 프로젝트의 이전 버전", |ui| {
                            let files = crate::recovery::previous(&self.p);
                            if files.is_empty() {
                                ui.label("아직 저장된 버전이 없습니다");
                            }
                            for (i, file) in files.into_iter().enumerate() {
                                let age = file
                                    .metadata()
                                    .ok()
                                    .and_then(|m| m.modified().ok())
                                    .and_then(|t| t.elapsed().ok())
                                    .map_or(0, |d| d.as_secs());
                                if ui
                                    .button(format!(
                                        "{}번째 최신 · {}분 {}초 전",
                                        i + 1,
                                        age / 60,
                                        age % 60
                                    ))
                                    .clicked()
                                {
                                    ui.close_menu();
                                    self.open(file);
                                }
                            }
                        });
                        if ui.button("GDSII 마스크 가져오기").clicked() {
                            ui.close_menu();
                            if let Some(path) = dialog(None, "gds") {
                                self.import_gds(path)
                            }
                        }
                        ui.separator();
                        if ui.button("콘택트 · 목표 검사와 DOE").clicked() {
                            ui.close_menu();
                            self.request(Action::Load(
                                serde_json::from_str(include_str!("../examples/Target-DOE.json"))
                                    .unwrap(),
                            ));
                        }
                        ui.menu_button("물리 공정 · DRAM · NAND", |ui| {
                            for (name, source) in [
                                (
                                    "식각 · 개구 폭 비교",
                                    include_str!("../examples/Physics-Etch.json"),
                                ),
                                (
                                    "DRAM · 원통형 전극",
                                    include_str!("../examples/Physics-DRAM.json"),
                                ),
                                (
                                    "NAND · 채널 홀 피복",
                                    include_str!("../examples/Physics-NAND.json"),
                                ),
                                (
                                    "NAND · 게이트 치환과 계단형 접속",
                                    include_str!("../examples/NAND-Stairs.json"),
                                ),
                            ] {
                                if ui.button(name).clicked() {
                                    ui.close_menu();
                                    self.request(Action::Load(
                                        serde_json::from_str(source).expect("physics example"),
                                    ));
                                }
                            }
                            ui.label(sub("DRAM · 공정 통합"));
                            for (name, source) in [
                                (
                                    "원통형 · Cylinder",
                                    include_str!("../examples/DRAM-Cylinder.json"),
                                ),
                                (
                                    "필러형 · Pillar",
                                    include_str!("../examples/DRAM-Pillar.json"),
                                ),
                            ] {
                                if ui.button(name).clicked() {
                                    ui.close_menu();
                                    self.request(Action::Load(
                                        serde_json::from_str(source).expect("bundled DRAM recipe"),
                                    ));
                                }
                            }
                        });
                        ui.menu_button("예제 및 새 설계", |ui| {
                            for (i, name) in EXAMPLES.iter().enumerate() {
                                if ui.button(*name).clicked() {
                                    ui.close_menu();
                                    self.request(Action::Load(Project::automatic_example(i)))
                                }
                            }
                        });
                    });
                    if appearance::tool_button(ui, "격자", 0).clicked() {
                        self.open_grid()
                    }
                    if appearance::tool_button(
                        ui,
                        if compact {
                            "검색"
                        } else {
                            "검색    Ctrl K"
                        },
                        1,
                    )
                    .on_hover_text("Ctrl+K 빠른 실행 · Ctrl+F 단계 찾기")
                    .clicked()
                    {
                        self.open_search(false);
                    }
                    if button(ui, if compact { "설계" } else { "설계 도구" }, false)
                        .on_hover_text("목표 탐색 · 변수 연동 · 이상 추적 · 공정 묶음")
                        .clicked()
                    {
                        self.design = Some(design::Panel::new(&self.p, self.index, self.probe));
                    }
                    let fails = self
                        .view
                        .as_ref()
                        .filter(|_| !self.pending)
                        .map_or(0, |ws| ws.targets.iter().filter(|g| !g.pass()).count());
                    let lab = if fails > 0 {
                        format!("검증 {fails}")
                    } else {
                        "검증".into()
                    };
                    if ui
                        .add(
                            Button::new(RichText::new(lab).font(bold(13.)).color(if fails > 0 {
                                WARN
                            } else {
                                BLUE
                            }))
                            .fill(PALE)
                            .corner_radius(8),
                        )
                        .on_hover_text("설계 목표 · 공정 이력 · 정밀 계산 · 형상 분석 · 3D 도구 · DOE · 성능 분석")
                        .clicked()
                    {
                        self.lab.open = !self.lab.open;
                        self.play = None;
                    }
                    if has_mask(&self.p.steps[self.index].op) {
                        if button(ui, "마스크 편집", true)
                            .on_hover_text("M · 현재 단계의 마스크 편집 또는 새로 그리기")
                            .clicked()
                        {
                            self.edit_mask_at(self.index);
                        }
                    } else {
                        ui.scope(|ui| {
                            ui.visuals_mut().widgets.inactive.weak_bg_fill = PALE;
                            ui.menu_button(
                                RichText::new("마스크 편집").font(bold(13.)).color(BLUE),
                                |ui| {
                                    self.play = None;
                                    ui.label(sub("편집할 공정 선택"));
                                    ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                                        for i in (1..self.p.steps.len()).rev() {
                                            let s = &self.p.steps[i];
                                            if !has_mask(&s.op) {
                                                continue;
                                            }
                                            let mask = self
                                                .p
                                                .masks
                                                .get(s.mask as usize)
                                                .map_or("새 마스크", |m| m.name.as_str());
                                            if ui
                                                .button(format!(
                                                    "{}  {}  ·  {}",
                                                    i + 1,
                                                    s.name,
                                                    mask
                                                ))
                                                .clicked()
                                            {
                                                ui.close_menu();
                                                self.edit_mask_at(i);
                                            }
                                        }
                                    });
                                    if ui.button("+ 공정 추가 후 그리기").clicked() {
                                        ui.close_menu();
                                        self.open_composer(self.index);
                                    }
                                },
                            );
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, "저장", true)
                            .on_hover_text(self.docs.current.as_ref().map_or_else(
                                || "Ctrl+S · 저장 위치 선택".to_owned(),
                                |(path, _)| {
                                    format!(
                                        "Ctrl+S · {}\nCtrl+Shift+S · 다른 이름으로 저장",
                                        path.display()
                                    )
                                },
                            ))
                            .clicked()
                        {
                            self.save();
                        }
                        if ui
                            .add_enabled(
                                !self.pending && self.error.is_empty(),
                                Button::new("PNG").corner_radius(8),
                            )
                            .on_hover_text("현재 화면 내보내기")
                            .clicked()
                        {
                            self.capture = dialog(Some("NanoFab.png"), "png")
                        }
                        if button(ui, "?", false).clicked() {
                            self.help = true
                        }
                        ui.add_enabled_ui(!self.redo.is_empty(), |ui| {
                            if appearance::tool_button(ui, "다시", 3)
                                .on_hover_text("다시 실행")
                                .clicked()
                            {
                                self.history(true)
                            }
                        });
                        ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                            if appearance::tool_button(ui, "취소", 2)
                                .on_hover_text("실행 취소")
                                .clicked()
                            {
                                self.history(false)
                            }
                        });
                        if button(
                            ui,
                            if self.layout.focus {
                                "패널"
                            } else {
                                "확대"
                            },
                            false,
                        )
                        .on_hover_text("F11 · 양쪽 패널 표시 전환")
                        .clicked()
                        {
                            self.layout.focus = !self.layout.focus;
                        }
                        let available = ui.available_width();
                        ui.allocate_ui_with_layout(
                            vec2(available, 38.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let each = ((available - 10.) / 4.).clamp(38., 52.);
                                ui.add_space(((available - each * 4. - 6.) * 0.5).max(0.));
                                segment(ui, &["분할", "3D", "단면", "4분할"], &mut self.mode, each)
                            },
                        );
                    });
                });
            });
    }
    fn footer(&mut self, ctx: &Context) {
        self.monitor.refresh();
        ctx.request_repaint_after(Duration::from_secs(1));
        TopBottomPanel::bottom("status")
            .exact_height(33.)
            .frame(
                Frame::NONE
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(16, 0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(9.), Sense::hover());
                    ui.painter().circle_filled(
                        r.center(),
                        4.,
                        if self.pending {
                            Color32::ORANGE
                        } else if self.error.is_empty() {
                            Color32::from_rgb(28, 184, 114)
                        } else {
                            Color32::RED
                        },
                    );
                    ui.label(sub(if self.pending {
                        "계산 중".into()
                    } else if self.error.is_empty() {
                        format!("공정 계산 {:.1} ms", self.ms)
                    } else {
                        "계산 중단".into()
                    }));
                    if self.pending && ui.small_button("중단").clicked() {
                        self.ticket
                            .store(self.gen + 1, std::sync::atomic::Ordering::Relaxed);
                        self.gen += 1;
                        self.pending = false;
                        self.pending_cut = None;
                        self.error = "취소됨".into();
                        self.play = None;
                        self.view = None;
                    }
                    if !self.pending
                        && !self.error.is_empty()
                        && ui.small_button("재계산").clicked()
                    {
                        self.run();
                    }
                    ui.label(sub(&self.monitor.label))
                        .on_hover_text("앱 CPU 사용률 · 1코어 100% / 실제 상주 메모리");
                    let d = &self.p.die;
                    ui.label(sub(format!(
                        "   {} 스레드 · {}     /     {} nm 격자     /     {} {} × {} nm",
                        rayon::current_num_threads(),
                        if self.limited {
                            "16 GB 제한"
                        } else {
                            "OS 제한 미적용"
                        },
                        d.label(),
                        if d.auto { "자동" } else { "고정" },
                        d.w as f32 * d.axes()[0],
                        d.d as f32 * d.axes()[1]
                    )));
                    if let Some(v) = &self.view {
                        ui.label(sub(format!(
                            "   /     높이 {} nm     /     구조 {:.2} MiB",
                            (v.v.height() * crate::grid::ticks(v.v.unit)) as f32 / 10.,
                            v.v.bytes() as f32 / 1048576.
                        )))
                        .on_hover_text(
                            "현재 압축 구조의 배열 용량입니다. 렌더링, 캐시, 작업 공간 제외",
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(sub(if self.dirty() {
                            "수정됨"
                        } else if ctx.screen_rect().width() < 1200. {
                            "2.0"
                        } else {
                            "NanoFab Studio    2.0"
                        }));
                    });
                });
            });
    }
    fn toggle_play(&mut self) {
        if self.play.is_some() {
            self.play = None
        } else {
            if self.sequence.mode == 1 {
                self.sequence.mode = 0;
            }
            if self.index + 1 == self.p.steps.len() {
                self.jump(0)
            }
            self.play = Some(Instant::now())
        }
    }
    fn timeline(&mut self, ctx: &Context) {
        let width = if ctx.screen_rect().width() < 1220. {
            211.
        } else {
            249.
        };
        SidePanel::left("timeline")
            .exact_width(width)
            .resizable(false)
            .frame(
                Frame::NONE
                    .fill(Color32::from_rgb(249, 250, 252))
                    .inner_margin(Margin::symmetric(12, 14)),
            )
            .show_separator_line(true)
            .show_animated(ctx, !self.layout.focus, |ui| {
                ui.add(
                    TextEdit::singleline(&mut self.p.name)
                        .font(bold(16.))
                        .frame(false)
                        .desired_width(width - 28.)
                        .char_limit(50),
                );
                ui.horizontal(|ui| {
                    ui.label(sub(format!(
                        "공정 순서    {} / {}",
                        self.index + 1,
                        self.p.steps.len()
                    )));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(
                            ui,
                            if self.play.is_some() {
                                "정지"
                            } else {
                                "재생"
                            },
                            false,
                        )
                        .clicked()
                        {
                            self.toggle_play()
                        }
                    });
                });
                self.sequence_bar(ui);
                ui.separator();
                panel_scroll(ui);
                let max = ui.available_height() - 86.;
                enum RowAction {
                    Select,
                    Add,
                    Copy,
                    Toggle,
                    Mask,
                    Drop(usize),
                }
                if self.scroll_to {
                    self.sequence
                        .folded
                        .remove(sequence::group(&self.p.steps[self.index]));
                }
                let mut action = None;
                ScrollArea::vertical()
                    .max_height(max)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.;
                        for (i, s) in self.p.steps.iter().enumerate() {
                            let group = sequence::group(s);
                            if !group.is_empty() {
                                let folded = self.sequence.folded.contains(group);
                                if i == 0 || sequence::group(&self.p.steps[i - 1]) != group {
                                    let count = self.p.steps[i..]
                                        .iter()
                                        .take_while(|s| sequence::group(s) == group)
                                        .count();
                                    let text = format!(
                                        "{}   {group}    ·    {count}",
                                        if folded { "+" } else { "−" }
                                    );
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 25.],
                                            Button::new(
                                                RichText::new(text).font(bold(12.)).color(MUTED),
                                            )
                                            .truncate()
                                            .fill(SOFT)
                                            .stroke(Stroke::NONE),
                                        )
                                        .clicked()
                                    {
                                        if folded {
                                            self.sequence.folded.remove(group);
                                        } else {
                                            self.sequence.folded.insert(group.to_owned());
                                        }
                                    }
                                }
                                if self.sequence.folded.contains(group) {
                                    continue;
                                }
                            }
                            let (r, resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 50.),
                                if i == 0 {
                                    Sense::click()
                                } else {
                                    Sense::click_and_drag()
                                },
                            );
                            if i > 0 {
                                resp.dnd_set_drag_payload(sequence::Drag(i));
                            }
                            let on = i == self.index;
                            let later = i > self.end() || s.off;
                            let plus = Rect::from_center_size(
                                r.right_center() - vec2(19., 0.),
                                Vec2::splat(28.),
                            );
                            let over_plus = resp.hovered() && ui.rect_contains_pointer(plus);
                            if resp.clicked() {
                                action = Some((
                                    i,
                                    if over_plus {
                                        RowAction::Add
                                    } else {
                                        RowAction::Select
                                    },
                                ));
                            }
                            resp.context_menu(|ui| {
                                let mut item = |title: &str, choice| {
                                    if ui.button(title).clicked() {
                                        action = Some((i, choice));
                                        ui.close_menu();
                                    }
                                };
                                item("다음에 공정 추가", RowAction::Add);
                                if i > 0 {
                                    item("단계 복제", RowAction::Copy);
                                    if has_mask(&s.op) {
                                        item(
                                            if s.follows() {
                                                "고정 마스크로 전환"
                                            } else if s.mask >= 0 {
                                                "마스크 편집"
                                            } else {
                                                "새 마스크"
                                            },
                                            RowAction::Mask,
                                        );
                                    }
                                    item(
                                        if s.off {
                                            "단계 켜기"
                                        } else {
                                            "단계 끄기"
                                        },
                                        RowAction::Toggle,
                                    );
                                }
                            });
                            if self.scroll_to && on {
                                resp.scroll_to_me(None);
                                self.scroll_to = false
                            }
                            let p = ui.painter();
                            if self.batch.selected.contains(&i) {
                                p.rect_filled(r, 10, PALE);
                            }
                            if on || resp.hovered() {
                                p.rect_filled(r, 10, if on { BLUE } else { SOFT });
                            }
                            if let Some(why) =
                                batch::dependency(&self.p.steps[self.index], s, self.index, i)
                            {
                                p.rect_filled(
                                    Rect::from_min_size(
                                        r.left_top() + vec2(1., 7.),
                                        vec2(3., r.height() - 14.),
                                    ),
                                    2,
                                    Color32::from_rgb(0, 165, 130),
                                );
                                resp.clone().on_hover_text(why);
                            }
                            let a = r.left_center();
                            let fg = if on {
                                WHITE
                            } else if later {
                                MUTED
                            } else {
                                INK
                            };
                            let dim = if on {
                                Color32::from_rgb(204, 229, 255)
                            } else {
                                MUTED
                            };
                            txt(
                                p,
                                a + vec2(20., 0.),
                                Align2::CENTER_CENTER,
                                format!("{:02}", i + 1),
                                11.,
                                true,
                                dim,
                            );
                            p.rect_filled(
                                Rect::from_center_size(a + vec2(41., 0.), vec2(5., 27.)),
                                3,
                                self.p.materials.color(s.mat),
                            );
                            let mut clip = r.shrink(4.);
                            if on || resp.hovered() {
                                clip.max.x = plus.left() - 2.;
                                p.rect_filled(
                                    plus,
                                    8,
                                    if over_plus {
                                        WHITE
                                    } else if on {
                                        Color32::from_white_alpha(40)
                                    } else {
                                        PALE
                                    },
                                );
                                txt(
                                    p,
                                    plus.center(),
                                    Align2::CENTER_CENTER,
                                    "+",
                                    18.,
                                    true,
                                    if on && !over_plus { WHITE } else { BLUE },
                                );
                                if over_plus {
                                    resp.clone()
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text("다음에 공정 추가");
                                }
                            }
                            let textp = p.with_clip_rect(p.clip_rect().intersect(clip));
                            txt(
                                &textp,
                                a + vec2(54., -9.),
                                Align2::LEFT_CENTER,
                                s.name.clone(),
                                13.,
                                true,
                                fg,
                            );
                            let suffix = if s.op == "stack" && !s.off {
                                format!("{}회 반복", s.param("cycles", 2.))
                            } else if s.op == "ald" && !s.off && s.params.contains_key("cycles") {
                                format!(
                                    "{}회 × {} nm",
                                    s.param("cycles", 1.),
                                    s.param("gpcNm", 0.1)
                                )
                            } else if s.physics() > 0 && !s.off {
                                if matches!(s.op.as_str(), "ald" | "spacer") {
                                    format!("물리 · {} nm", s.nm)
                                } else {
                                    format!(
                                        "{} · {:.1}초",
                                        if s.physics() == 1 { "물리" } else { "정밀" },
                                        s.time_s()
                                    )
                                }
                            } else if !s.off && s.params.contains_key("referenceMat") {
                                format!("기준막 아래 {} nm", s.nm)
                            } else if !s.off && s.op == "multi" {
                                format!("{}초", s.param("seconds", 60.))
                            } else if s.off {
                                "비활성".into()
                            } else if s.recess_target() {
                                format!("목표 {} nm", s.nm)
                            } else if s.cmp_removal() {
                                format!("{} nm 제거", s.nm)
                            } else if has_nm(&s.op) {
                                format!("{} nm", s.nm)
                            } else {
                                label(&s.op).into()
                            };
                            txt(
                                &textp,
                                a + vec2(54., 10.),
                                Align2::LEFT_CENTER,
                                format!(
                                    "{}   ·   {}",
                                    self.p.materials.name(s.mat as usize),
                                    suffix
                                ),
                                11.5,
                                false,
                                dim,
                            );
                            if let Some(source) = resp.dnd_hover_payload::<sequence::Drag>() {
                                let before = i > 0
                                    && ui.input(|input| {
                                        input
                                            .pointer
                                            .hover_pos()
                                            .is_some_and(|pos| pos.y < r.center().y)
                                    });
                                self.tools.drag_preview(
                                    ui,
                                    &self.p,
                                    &self.batch.selected,
                                    self.gen,
                                    source.0,
                                    if before { i } else { i + 1 },
                                );
                                let y = if before { r.top() } else { r.bottom() };
                                let p = ui.painter();
                                p.line_segment(
                                    [pos2(r.left(), y), pos2(r.right(), y)],
                                    Stroke::new(3., BLUE),
                                );
                                let edge = ui.clip_rect();
                                if let Some(pos) = ui.input(|input| input.pointer.hover_pos()) {
                                    if pos.y < edge.top() + 25. {
                                        ui.scroll_with_delta(vec2(0., 8.));
                                    }
                                    if pos.y > edge.bottom() - 25. {
                                        ui.scroll_with_delta(vec2(0., -8.));
                                    }
                                }
                                if resp.dnd_release_payload::<sequence::Drag>().is_some() {
                                    action = Some((
                                        source.0,
                                        RowAction::Drop(if before { i } else { i + 1 }),
                                    ));
                                }
                            }
                        }
                    });
                if let Some((i, choice)) = action {
                    self.play = None;
                    match choice {
                        RowAction::Select => self.batch_click(i, ui.input(|i| i.modifiers)),
                        RowAction::Add => self.open_composer(i),
                        RowAction::Copy => self.duplicate(i),
                        RowAction::Drop(gap) => self.move_rows(i, gap, true),
                        RowAction::Toggle => self.p.steps[i].off = !self.p.steps[i].off,
                        RowAction::Mask => {
                            self.jump(i);
                            self.tab = 0;
                            self.mask = Some(
                                usize::try_from(self.p.steps[i].mask).unwrap_or(self.p.masks.len()),
                            );
                        }
                    }
                }
                if ui
                    .add_sized(
                        [ui.available_width(), 30.],
                        Button::new(format!(
                            "일괄 편집 · 표 편집  {}",
                            self.batch.selected.len()
                        ))
                        .corner_radius(8),
                    )
                    .clicked()
                {
                    self.batch.open = true;
                }
                if ui
                    .add_sized(
                        [ui.available_width(), 36.],
                        Button::new(
                            RichText::new("+  공정 추가     A")
                                .color(BLUE)
                                .font(bold(13.)),
                        )
                        .fill(PALE)
                        .corner_radius(9),
                    )
                    .clicked()
                {
                    self.open_composer(self.index)
                }
            });
    }
    fn inspector(&mut self, ctx: &Context) {
        let mut goto = None;
        let mut hole = None;
        let mut export_holes = false;
        let width = if ctx.screen_rect().width() < 1220. {
            240.
        } else {
            276.
        };
        SidePanel::right("inspect")
            .exact_width(width)
            .resizable(false)
            .frame(
                Frame::NONE
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(17, 15)),
            )
            .show_separator_line(true)
            .show_animated(ctx, !self.layout.focus, |ui| {
                let width = (ui.available_width() - 6.) / 3.;
                segment(
                    ui,
                    &["공정 설정", "구조 분석", "층 정보"],
                    &mut self.tab,
                    width,
                );
                if self.tab == 2 {
                    self.layers_panel(ui);
                    return;
                }
                if self.tab == 1 {
                    ScrollArea::vertical()
                        .id_salt("analysis")
                        .show(ui, |ui| self.analysis(ui));
                    return;
                }
                self.quick_condition(ui);
                panel_scroll(ui);
                ScrollArea::vertical()
                    .id_salt(("step-body", self.index))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let w = ui.available_width();
                        let idx = self.index;
                        let total = self.p.steps.len();
                        let u = self.p.die.axes()[2];
                        let usage = conditions::usage(&self.p.steps, self.p.masks.len());
                        let mut copy_mask = None;
                        let s = &mut self.p.steps[idx];
                        ui.horizontal(|ui| {
                            ui.label(sub(format!("단계 {:02}", idx + 1)));
                            if ui
                                .link("+ 재료")
                                .on_hover_text("프로젝트 재료 추가 · 이름, 색상과 분류 관리")
                                .clicked()
                            {
                                self.material_dialog =
                                    Some(materials::Dialog::new(&self.p.materials));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if idx > 0 {
                                    let mut active = !s.off;
                                    if ui
                                        .toggle_value(
                                            &mut active,
                                            if s.off { "꺼짐" } else { "활성" },
                                        )
                                        .clicked()
                                    {
                                        s.off = !active
                                    }
                                }
                            });
                        });
                        ui.add(
                            TextEdit::singleline(&mut s.name)
                                .font(bold(14.))
                                .desired_width(w)
                                .char_limit(50)
                                .margin(Margin::symmetric(9, 6)),
                        );
                        let at_step = !self.pending
                            && (self.sequence.mode != 1 || idx + 1 == total)
                            && !s.off;
                        let top = self
                            .view
                            .as_ref()
                            .filter(|_| at_step)
                            .and_then(|v| v.previous_top);
                        conditions::basic(ui, &self.p.materials, s, u, top);
                        if idx > 0 && !s.off {
                            batch::scrub(ui, s, u);
                        }
                        if !s.off
                            && (has_nm(&s.op) || s.op == "multi")
                            && ui.small_button("세 조건 비교  ·  A / B / C").clicked()
                        {
                            self.sweep = Some(sweep::Sweep::new(s, idx, self.slice, u));
                        }
                        if at_step {
                            if let Some((changed, label)) = self
                                .view
                                .as_ref()
                                .and_then(|w| w.effect.as_ref())
                                .filter(|(_, label)| !label.is_empty())
                            {
                                ui.label(sub(label).color(if *changed {
                                    MUTED
                                } else {
                                    Color32::from_rgb(182, 77, 0)
                                }))
                                .on_hover_text(
                                    if s.op == "cmp" {
                                        "정지층, 디싱과 침식을 반영한 연마 후 최저·최고 표면입니다."
                                    } else {
                                        "적용 영역의 공정 직전 높이와 전체 재료 변화 여부"
                                    },
                                );
                            }
                        }
                        if let Some(work) = self.view.as_ref().filter(|_| at_step) {
                            if s.physics() > 0 && !work.v.physics_note.is_empty() {
                                ui.label(sub(&work.v.physics_note));
                            }
                            let report = &work.outcome;
                            if matches!(s.op.as_str(), "etch" | "multi" | "hole") {
                                if work.effect.is_none() || work.v.ids.len() > 1_048_576 {
                                    ui.label(sub(
                                        "자동 검사 범위 초과 · 관심 영역을 잘라 검사하세요.",
                                    ));
                                } else if s.op == "multi" && !s.params.contains_key("stopMat") {
                                    ui.label(sub(
                                        "정지층을 선택하면 개구별 도달률을 확인할 수 있습니다.",
                                    ));
                                }
                            }
                            if !report.text.is_empty() {
                                ui.label(sub(&report.text).color(if report.site.is_some() {
                                    Color32::from_rgb(172, 83, 0)
                                } else {
                                    BLUE
                                }));
                            }
                            if let Some(site) = report.site {
                                if ui.small_button("첫 위치 단면 보기").clicked() {
                                    goto = Some(site);
                                }
                            }
                            hole = report.apertures.panel(
                                ui,
                                &work.v,
                                self.review.marker,
                                &mut export_holes,
                            );
                            if !report.openings.is_empty() {
                                ui.collapsing(
                                    format!("개구 {}개 · 측방 거리", report.openings.len()),
                                    |ui| {
                                        ui.label(sub("가장 가까운 개구 기준 XY 격자 거리"));
                                        ScrollArea::vertical().max_height(120.).show_rows(
                                            ui,
                                            22.,
                                            report.openings.len(),
                                            |ui, range| {
                                                for j in range {
                                                    let (i, dist) = report.openings[j];
                                                    if ui
                                                        .link(format!(
                                                            "개구 {}   {} nm",
                                                            j + 1,
                                                            dist as f32 / 10.
                                                        ))
                                                        .clicked()
                                                    {
                                                        let (x, y) = (i % work.v.w, i / work.v.w);
                                                        goto = Some([
                                                            x,
                                                            y,
                                                            work.v
                                                                .col(x, y)
                                                                .len()
                                                                .saturating_sub(1),
                                                        ]);
                                                    }
                                                }
                                            },
                                        );
                                    },
                                );
                            }
                        }
                        if has_mask(&s.op) {
                            conditions::mask_picker(
                                ui,
                                s,
                                &self.p.materials,
                                &self.p.masks,
                                &self.p.die,
                                &usage,
                            );
                            if s.mask >= 0 {
                                let m = &self.p.masks[s.mask as usize];
                                let r = mask_canvas(ui, m, &self.p.die, s, 95.);
                                let axis = if self.slice.axis == 0 { 0 } else { 1 };
                                let dims = [self.p.die.w, self.p.die.d];
                                let shift = ui.input(|i| i.modifiers.shift);
                                if r.dragged() || r.clicked() && shift {
                                    if let Some(pos) = r.interact_pointer_pos() {
                                        let q = (pos - r.rect.min) / r.rect.size();
                                        let xy = [q.x, 1. - q.y];
                                        self.slice.axis = axis;
                                        self.slice.pos = ((xy[axis] * dims[axis] as f32) as usize)
                                            .min(dims[axis] - 1);
                                        self.ab = None;
                                        self.slice.cut = true;
                                        self.review.marker = None;
                                        self.anchor = None;
                                        if self.mode == 1 {
                                            self.mode = 0;
                                        }
                                    }
                                }
                                if self.ab.is_none() && self.slice.axis != 2 {
                                    let q = (self.slice.pos as f32 + 0.5) / dims[axis] as f32;
                                    let map = r.rect;
                                    let (a, b) = if axis == 1 {
                                        let y = map.bottom() - q * map.height();
                                        (pos2(map.left() - 6., y), pos2(map.right() + 6., y))
                                    } else {
                                        let x = map.left() + q * map.width();
                                        (pos2(x, map.top() - 2.), pos2(x, map.bottom() + 2.))
                                    };
                                    let p = ui.painter();
                                    p.line_segment([a, b], Stroke::new(3., WHITE));
                                    p.line_segment(
                                        [a, b],
                                        Stroke::new(1.4, Color32::from_rgb(232, 68, 77)),
                                    );
                                }
                                if r.on_hover_text(
                                    "클릭 편집 · 드래그 또는 Shift+클릭으로 단면 이동",
                                )
                                .clicked()
                                    && !shift
                                {
                                    self.mask = Some(s.mask as usize)
                                }
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.;
                                ui.spacing_mut().button_padding.x = 7.;
                                if let Ok(i) = usize::try_from(s.mask) {
                                    let shared = usage[i] > 1;
                                    if button(
                                        ui,
                                        if shared {
                                            "공유 편집"
                                        } else {
                                            "마스크 편집"
                                        },
                                        false,
                                    )
                                    .on_hover_text("이 마스크를 쓰는 모든 공정에 반영 · M")
                                    .clicked()
                                    {
                                        self.mask = Some(i)
                                    }
                                    if shared
                                        && ui
                                            .add_enabled_ui(self.p.masks.len() < 320, |ui| {
                                                button(ui, "이 단계만", false)
                                            })
                                            .inner
                                            .on_hover_text("사본을 만들어 현재 공정에만 적용")
                                            .clicked()
                                    {
                                        copy_mask = Some(i);
                                    }
                                }
                                if ui
                                    .add_enabled_ui(self.p.masks.len() < 320, |ui| {
                                        button(
                                            ui,
                                            if s.follows() {
                                                "고정 마스크로 전환"
                                            } else if s.mask < 0 {
                                                "+ 새 마스크"
                                            } else {
                                                "+ 새로"
                                            },
                                            false,
                                        )
                                    })
                                    .inner
                                    .on_hover_text("Shift+M")
                                    .clicked()
                                {
                                    self.mask = Some(self.p.masks.len())
                                }
                            });
                        }
                        conditions::advanced(ui, &self.p.materials, s);
                        if let Some(i) = copy_mask {
                            let mut editor = editor::Editor::new(&self.p, i);
                            editor.copy_mask();
                            self.editor = Some(editor);
                            self.mask = Some(self.p.masks.len());
                        }
                        if idx > 0 {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.;
                                ui.spacing_mut().button_padding.x = 7.;
                                if button(ui, "↑", false).clicked() && idx > 1 {
                                    self.move_rows(idx, idx - 1, false)
                                }
                                if button(ui, "↓", false).clicked() && idx + 1 < total {
                                    self.move_rows(idx, idx + 2, false)
                                }
                                if button(ui, "복제", false).on_hover_text("Ctrl+D").clicked() {
                                    self.duplicate(idx)
                                }
                                if button(ui, "삭제", false).clicked() {
                                    self.p.steps.remove(idx);
                                    self.jump(idx.saturating_sub(1))
                                }
                            });
                        }
                        ui.add_space(4.);
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(title("재료 · 불투명도"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.link("전체 표시").clicked() {
                                    self.slice.hidden = 0;
                                    self.opacity = [100; MATERIAL_CAP];
                                    if let Some(v) = &mut self.view {
                                        v.mesh = None;
                                    }
                                }
                            });
                        });
                        if let Some(v) = &mut self.view {
                            let sum = v.stats[1..].iter().sum::<u64>().max(1);
                            ui.spacing_mut().item_spacing.y = 1.;
                            for (i, &count) in v.stats.iter().enumerate().skip(1) {
                                if count == 0 {
                                    continue;
                                }
                                let (r, resp) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 29.),
                                    Sense::click(),
                                );
                                let p = &ui.painter().clone();
                                let on = self.slice.hidden & (1 << i) == 0;
                                if resp.hovered() {
                                    p.rect_filled(r, 6, SOFT);
                                }
                                let a = r.left_center();
                                p.rect_filled(
                                    Rect::from_center_size(a + vec2(10., 0.), Vec2::splat(13.)),
                                    4,
                                    if on {
                                        v.v.materials.color(i as u8)
                                    } else {
                                        LINE
                                    },
                                );
                                txt(
                                    &p.with_clip_rect(p.clip_rect().intersect(Rect::from_min_max(
                                        r.min,
                                        r.max - vec2(100., 0.),
                                    ))),
                                    a + vec2(25., 0.),
                                    Align2::LEFT_CENTER,
                                    v.v.materials.name(i),
                                    13.,
                                    false,
                                    if on { INK } else { MUTED },
                                );
                                let pct = format!("{:.1}% 체적", count as f64 * 100. / sum as f64);
                                let area = Rect::from_center_size(
                                    r.right_center() - vec2(63., 0.),
                                    vec2(68., 24.),
                                );
                                if ui
                                    .put(
                                        area,
                                        DragValue::new(&mut self.opacity[i])
                                            .range(1..=100)
                                            .suffix("%"),
                                    )
                                    .on_hover_text(format!("3D 불투명도 · {pct}"))
                                    .changed()
                                {
                                    v.mesh = None;
                                }
                                let c = r.right_center() - vec2(12., 0.);
                                let stroke = Stroke::new(1.3, if on { BLUE } else { MUTED });
                                p.add(Shape::ellipse_stroke(c, vec2(8., 5.), stroke));
                                if on {
                                    p.circle_filled(c, 2.4, BLUE);
                                } else {
                                    p.line_segment([c - vec2(7., 7.), c + vec2(7., 7.)], stroke);
                                }
                                if resp.clicked()
                                    && resp
                                        .interact_pointer_pos()
                                        .is_none_or(|p| !area.contains(p))
                                {
                                    self.slice.hidden ^= 1 << i
                                }
                                if resp.secondary_clicked() {
                                    self.slice.hidden = !(1 << i)
                                }
                                resp.on_hover_text(format!(
                                    "{} · {} 번 · {} 복셀 · 우클릭 단독 표시",
                                    v.v.materials.name(i),
                                    i,
                                    count
                                ));
                            }
                        }
                    });
            });
        if let Some(site) = goto {
            self.through(1, site);
        }
        if let Some(site) = hole {
            self.through(1, site);
            self.tab = 0;
        }
        if export_holes {
            if let (Some(work), Some(path)) = (&self.view, dialog(Some("openings.csv"), "csv")) {
                let result = std::fs::File::create(path).and_then(|file| {
                    work.outcome
                        .apertures
                        .write(&work.v, &mut std::io::BufWriter::new(file))
                });
                self.message(
                    result
                        .map(|_| "개구별 검사 CSV 저장 완료".into())
                        .map_err(|e| e.to_string()),
                );
            }
        }
    }
    fn center(&mut self, ui: &mut Ui) {
        if !self.error.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(&self.error).color(Color32::DARK_RED))
            });
            return;
        }
        let Some(mut ws) = self.view.take() else {
            ui.centered_and_justified(|ui| ui.label("구조 계산 중…"));
            return;
        };
        if self.mode == 3 {
            self.four(ui, &mut ws);
            self.view = Some(ws);
            return;
        }
        let bounds = ui.max_rect();
        let (mut left, mut right) = (bounds, bounds);
        if self.mode == 0 {
            let min = (285. / bounds.width()).min(0.5);
            self.split = self.split.clamp(min, 1. - min);
            let x = bounds.left() + bounds.width() * self.split;
            let grip =
                Rect::from_center_size(pos2(x, bounds.center().y), vec2(10., bounds.height()));
            let handle = ui
                .interact(grip, ui.id().with("divider"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text("드래그로 폭 조절 · 더블클릭으로 반반");
            if handle.double_clicked() {
                self.split = 0.5;
            } else if handle.dragged() {
                self.split =
                    (self.split + handle.drag_delta().x / bounds.width()).clamp(min, 1. - min);
            }
            let x = bounds.left() + bounds.width() * self.split;
            left.max.x = x - 5.;
            right.min.x = x + 5.;
            line(
                ui.painter(),
                pos2(x, bounds.top()),
                pos2(x, bounds.bottom()),
                LINE,
            );
            ui.painter().rect_filled(
                Rect::from_center_size(pos2(x, bounds.center().y), vec2(4., 43.)),
                2,
                if handle.hovered() || handle.dragged() {
                    BLUE
                } else {
                    Color32::from_rgb(192, 203, 219)
                },
            );
        }
        if self.mode != 2 {
            let r = left;
            ui.scope_builder(UiBuilder::new().id_salt("scene").max_rect(r), |ui| {
                ui.set_clip_rect(r);
                let bar = Rect::from_min_size(r.min, vec2(r.width(), 47.));
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(bar.shrink2(vec2(15., 0.)))
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let old_part=ws.part;
                        if (ws.added.is_some() || ws.removed.is_some()) && self.sequence.mode==2{
                            for (idx,text,visible) in [(3,"변화",ws.impact.is_some()),(1,"추가",ws.added.is_some()),(2,"제거",ws.removed.is_some())]{
                                if visible && ui.selectable_label(ws.part==idx,text).on_hover_text("현재 공정에서 해당 재료만 분리해 표시 · 다시 누르면 전체 보기").clicked(){
                                    ws.part=if ws.part==idx{0}else{idx};
                                }
                            }
                        }else{
                            ws.part=0;
                            ui.label(title(if self.sequence.mode == 1 {
                                "3D 최종"
                            } else if r.width() < 320. {
                                "3D"
                            } else {
                                "3D 구조"
                            }));
                        }
                        if ws.part!=old_part{ws.full=None;ws.mesh=None;ws.frame=None;}
                        ui.add_space(3.);
                        if self.mode == 1 {
                            let old_axis = self.slice.axis;
                            segment(ui, &["YZ", "XZ", "XY"], &mut self.slice.axis, 37.);
                            if self.slice.axis != old_axis {
                                self.slice.pos = self.slice.dims(&ws.v)[self.slice.axis] / 2;
                            }
                        } else if ui.available_width() > 465. {
                            ui.label(sub("드래그 회전   ·   휠 확대"));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.available_width()>105. && button(ui, "맞춤", false).clicked() {
                                self.cam = Camera::default()
                            }
                            if ui.available_width() > 149. && button(ui, "위", false).clicked() {
                                self.cam = Camera {
                                    el: std::f32::consts::FRAC_PI_2,
                                    az: 0.,
                                    ..Default::default()
                                }
                            }
                            if ui.available_width()>103. && button(ui, "앞", false).clicked() {
                                self.cam = Camera {
                                    el: 0.,
                                    az: 0.,
                                    ..Default::default()
                                }
                            }
                            ui.toggle_value(&mut self.slice.cut, "절단")
                                .on_hover_text("Shift + 3D 드래그로 직교 단면 이동");
                        });
                    },
                );
                let area = Rect::from_min_max(bar.left_bottom(), r.max);
                self.scene(ui, area, &mut ws);
            });
        }
        if self.mode != 1 {
            let r = right;
            ui.scope_builder(UiBuilder::new().id_salt("section").max_rect(r), |ui| {
                ui.set_clip_rect(r);
                line(ui.painter(), r.left_top(), r.right_top(), LINE);
                let stacked = self.ab.is_none() && r.width() < 530.;
                let toolbar = Rect::from_min_size(r.min, vec2(r.width(), 48.));
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(toolbar.shrink2(vec2(13., 0.)))
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.label(title("단면"));
                        if self.ab.is_some() {
                            ui.label(title("A → B"));
                            if button(ui, "직교 단면", false).clicked() {
                                self.set_line(None)
                            }
                        } else {
                            let mut axis = match self.slice.axis {
                                1 => 0,
                                0 => 1,
                                _ => 2,
                            };
                            segment(
                                ui,
                                &["XZ", "YZ", "XY"],
                                &mut axis,
                                if r.width() < 300. { 32. } else { 40. },
                            );
                            let dim = match axis {
                                0 => 1,
                                1 => 0,
                                _ => 2,
                            };
                            let limit = self.slice.dims(&ws.v)[dim];
                            if self.slice.axis != dim {
                                self.slice.axis = dim;
                                self.slice.pos = limit / 2;
                                self.section_zoom = 1.;
                                self.section_pan = Vec2::ZERO;
                            }
                            if !stacked {
                                self.slice_controls(ui, &ws.v);
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(!self.pending, Button::new("CSV").corner_radius(8))
                                .clicked()
                            {
                                self.export(&ws.v)
                            }
                            if ui.available_width() > 51.
                                && ui
                                    .add_enabled(
                                        !self.pending,
                                        Button::new("비교")
                                            .selected(self.reference.is_some())
                                            .corner_radius(8),
                                    )
                                    .on_hover_text("B · 현재 단계 고정 또는 비교 종료")
                                    .clicked()
                            {
                                if self.sequence.mode == 2 {
                                    self.sequence.mode = 0;
                                }
                                self.reference = if self.reference.is_some() {
                                    None
                                } else {
                                    Some((ws.v.clone(), self.p.steps[self.end()].name.clone()))
                                };
                            }
                        });
                    },
                );
                let mut top = toolbar.bottom();
                if stacked {
                    let row = Rect::from_min_size(
                        toolbar.left_bottom() + vec2(14., 0.),
                        vec2(r.width() - 28., 31.),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(row)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().slider_width = (row.width() - 135.).max(40.);
                            self.slice_controls(ui, &ws.v);
                        },
                    );
                    top += 41.;
                }
                if let Some((_, name)) = &self.reference {
                    let strip =
                        Rect::from_min_size(pos2(r.left() + 12., top), vec2(r.width() - 24., 32.));
                    let p = ui.painter().with_clip_rect(strip);
                    p.rect_filled(strip, 8, SOFT);
                    let mut x = strip.left() + 10.;
                    for (title, c) in [
                        ("추가", Color32::from_rgb(0, 177, 123)),
                        ("제거", Color32::from_rgb(231, 70, 97)),
                        ("변경", Color32::from_rgb(243, 157, 38)),
                    ] {
                        p.circle_filled(pos2(x, strip.center().y), 4., c);
                        txt(
                            &p,
                            pos2(x + 9., strip.center().y),
                            Align2::LEFT_CENTER,
                            title,
                            11.,
                            true,
                            INK,
                        );
                        x += 43.;
                    }
                    let info = if strip.width() > 302. {
                        format!("기준 · {name}")
                    } else {
                        "B로 해제".into()
                    };
                    txt(
                        &p,
                        pos2(x + 5., strip.center().y),
                        Align2::LEFT_CENTER,
                        info,
                        12.,
                        false,
                        MUTED,
                    );
                    top += 36.;
                }
                self.section(ui, Rect::from_min_max(pos2(r.left(), top), r.max), &mut ws);
            });
        }
        if self.pending {
            let p = ui.painter();
            let r = Rect::from_center_size(bounds.center(), vec2(166., 39.));
            p.rect_filled(r, 12, INK);
            txt(
                p,
                r.center(),
                Align2::CENTER_CENTER,
                "계산 중 · 이전 구조",
                13.,
                true,
                WHITE,
            )
        }
        self.view = Some(ws)
    }
    fn slice_controls(&mut self, ui: &mut Ui, v: &Volume) {
        let axis = self.slice.axis;
        let limit = self.slice.dims(v)[axis] - 1;
        ui.label(sub(["X", "Y", "Z"][axis]));
        if self.mode == 1 || ui.available_width() > 340. {
            ui.spacing_mut().slider_width = (ui.available_width() - 178.).clamp(43., 240.);
        }
        ui.add(Slider::new(&mut self.slice.pos, 0..=limit).show_value(false));
        let origin = v.coordinate(axis, 0);
        let mut val = v.coordinate(axis, self.slice.pos);
        if ui
            .add(
                DragValue::new(&mut val)
                    .speed(v.pitch[axis])
                    .suffix(" nm")
                    .range(origin..=v.coordinate(axis, limit)),
            )
            .changed()
        {
            self.slice.pos = (((val - origin) / v.pitch[axis]).round() as usize).min(limit)
        }
    }
    fn scene(&mut self, ui: &mut Ui, r: Rect, ws: &mut Workspace) {
        let resp = ui.interact(r, ui.id().with("drag"), Sense::click_and_drag());
        let delta = resp.drag_delta();
        if self.direct.dragging(ui) {
        } else if resp.dragged_by(PointerButton::Primary)
            && ui.input(|i| i.modifiers.shift)
            && self.ab.is_none()
        {
            let axis = self.slice.axis;
            let limit = self.slice.dims(&ws.v)[axis] - 1;
            if let Some(pos) = resp.interact_pointer_pos() {
                let f = if axis == 2 {
                    (r.bottom() - pos.y) / r.height()
                } else {
                    (pos.x - r.left()) / r.width()
                };
                self.slice.pos = (f.clamp(0., 1.) * limit as f32).round() as usize;
                self.slice.cut = true;
            }
        } else if resp.dragged_by(PointerButton::Primary) {
            self.cam.az -= delta.x * 0.009;
            self.cam.el = (self.cam.el + delta.y * 0.008).clamp(-1.57, 1.57);
        } else if resp.dragged() {
            self.cam.pan[0] += delta.x / r.width();
            self.cam.pan[1] += delta.y / r.height()
        }
        let scroll = if resp.hovered() {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.
        };
        self.cam.zoom = (self.cam.zoom * (scroll * 0.003).exp()).clamp(0.25, 25.);
        if resp.double_clicked() {
            self.cam = Camera::default()
        }
        let displayed = match ws.part {
            1 => ws.added.as_ref().unwrap_or(&ws.v),
            2 => ws.removed.as_ref().unwrap_or(&ws.v),
            3 => ws.impact.as_ref().unwrap_or(&ws.v),
            _ => &ws.v,
        };
        let mut key = self.slice;
        if ws.part == 3 {
            key.hidden = 0;
        }
        key.pos = key.pos.min(key.dims(displayed)[key.axis] - 1);
        let diag = self.ab.filter(|_| key.cut);
        if self.ab.is_some() {
            key.cut = false
        }
        if !key.cut {
            key.pos = 0;
            key.axis = 0
        }
        if ws
            .mesh
            .as_ref()
            .is_none_or(|(s, m)| *s != key || m.line != diag || m.region != self.review.box_xy)
        {
            let reuse = key.cut
                && key.axis < 2
                && diag.is_none()
                && self.review.box_xy.is_none()
                && displayed.ids.len() >= 32_768
                && self.opacity.iter().all(|&n| n == 100);
            if reuse && ws.full.as_ref().is_none_or(|m| m.hidden() != key.hidden) {
                ws.full = Mesh::build(
                    displayed,
                    Slice {
                        cut: false,
                        hidden: key.hidden,
                        ..Default::default()
                    },
                )
                .ok();
            }
            let clipped = if reuse {
                ws.full
                    .as_ref()
                    .and_then(|m| m.clipped(displayed, key, self.opacity))
            } else {
                None
            };
            match clipped.map_or_else(
                || Mesh::update(displayed, key, self.opacity, diag, self.review.box_xy, None),
                Ok,
            ) {
                Ok(m) => {
                    ws.mesh = Some((key, m));
                    ws.frame = None
                }
                Err(e) => {
                    txt(
                        ui.painter(),
                        r.center(),
                        Align2::CENTER_CENTER,
                        e,
                        13.,
                        false,
                        INK,
                    );
                    return;
                }
            }
        }
        let mesh = &ws.mesh.as_ref().unwrap().1;
        let high = !resp.dragged()
            && scroll.abs() < 0.1
            && !ui.ctx().is_being_dragged(resp.id)
            && !ui.input(|i| {
                i.pointer.primary_down()
                    && (resp.hovered()
                        || self.mode != 1
                            && self.slice.cut
                            && i.pointer
                                .interact_pos()
                                .is_some_and(|p| ui.max_rect().contains(p)))
            });
        let scale = if high {
            (ui.ctx().pixels_per_point() * 1.55).min(3.)
        } else if mesh.ray || mesh.len() > 35000 {
            0.65
        } else {
            0.87
        };
        let budget = if mesh.ray {
            if high {
                1_500_000.
            } else {
                350_000.
            }
        } else {
            5_000_000.
        };
        let scale =
            (scale * if high { 1. } else { ws.motion_scale }).min((budget / r.area()).sqrt());
        let (w, h) = (
            (r.width() * scale).max(2.) as usize,
            (r.height() * scale).max(2.) as usize,
        );
        if ws
            .frame
            .as_ref()
            .is_none_or(|(c, q, f, _)| *c != self.cam || *q != high || f.w != w || f.h != h)
        {
            let started = Instant::now();
            let (mut img, frame) =
                render::render_surface(displayed, mesh, self.cam, w, h, high, self.smooth);
            if self.layout.dark {
                frame.dim_background(&mut img);
            }
            ws.last_draw = started.elapsed().as_secs_f32() * 1000.;
            if !high {
                if !ui.input(|i| i.pointer.primary_down()) {
                    ui.ctx().request_repaint_after(Duration::from_millis(60));
                }
                let target = if ws.last_draw > 16. {
                    0.82
                } else if ws.last_draw < 8. {
                    1.1
                } else {
                    1.
                };
                ws.motion_scale = (ws.motion_scale * target).clamp(0.45, 1.);
            }
            let img = if high {
                downsample(img, ui.ctx().pixels_per_point() / scale)
            } else {
                img
            };
            let tex = ui.ctx().load_texture("model", img, TextureOptions::NEAREST);
            ws.frame = Some((self.cam, high, frame, tex));
        }
        let (_, _, frame, tex) = ws.frame.as_ref().unwrap();
        let p = ui.painter().with_clip_rect(r);
        p.image(
            tex.id(),
            r,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            WHITE,
        );
        let project = |xyz: [usize; 3]| {
            let a = frame.proj.project(xyz.map(|n| n as f32 + 0.5));
            r.min + vec2(a[0] / frame.w as f32, a[1] / frame.h as f32) * r.size()
        };
        if ws.part == 0 {
            self.tools.overlay(self.gen, &p, project);
            let dims = self.slice.dims(&ws.v);
            let zscale = (project([0, 0, 1]).y - project([0, 0, 0]).y).abs();
            self.edit_boundary(ui, &resp, &ws.v, zscale, |pos| {
                let q = (pos - r.min) / r.size();
                frame.pick(q.x, q.y).map(|(xyz, _)| {
                    std::array::from_fn(|k| (xyz[k].floor() as usize).min(dims[k] - 1))
                })
            });
        }
        for f in self.review.findings.iter().filter(|f| f.bad) {
            p.circle(
                project(f.xyz),
                4.,
                Color32::from_rgb(231, 55, 72),
                Stroke::new(1., WHITE),
            );
        }
        if let Some(xyz) = self.review.marker {
            let q = project(xyz);
            p.circle_stroke(q, 9., Stroke::new(4., WHITE));
            p.circle_stroke(q, 9., Stroke::new(2., Color32::RED));
            p.circle_filled(q, 3., Color32::RED);
        }
        let c = r.left_bottom() + vec2(43., -40.);
        for (i, col) in [
            Color32::from_rgb(223, 84, 94),
            Color32::from_rgb(23, 165, 121),
            BLUE,
        ]
        .iter()
        .enumerate()
        {
            let v = frame.proj.direction(i);
            let d = vec2(v[0], v[1]);
            if d.length() < 0.1 {
                continue;
            }
            p.line_segment([c, c + d * 20.], Stroke::new(2., *col));
            txt(
                &p,
                c + d * 30.,
                Align2::CENTER_CENTER,
                ["X", "Y", "Z"][i],
                11.,
                true,
                *col,
            )
        }
        let nm_per_px = ws.v.unit * w as f32 / (frame.proj.scale * r.width());
        let bar = nice(90. * nm_per_px);
        let end = r.right_bottom() - vec2(21., 20.);
        let start = end - vec2(bar / nm_per_px, 0.);
        p.line_segment([start, end], Stroke::new(2., MUTED));
        for a in [start, end] {
            line(&p, a - vec2(0., 4.), a + vec2(0., 4.), MUTED)
        }
        txt(
            &p,
            end - vec2(0., 6.),
            Align2::RIGHT_BOTTOM,
            format!("{} nm", bar),
            11.,
            true,
            MUTED,
        );
        if self.mode == 1 && self.ab.is_none() {
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(r.min + vec2(14., 12.), vec2(300., 32.)))
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| self.slice_controls(ui, &ws.v),
            );
        }
        self.gizmos(ui, r, frame, &ws.v, ws.part);
        if let Some(pos) = resp.hover_pos().filter(|_| ws.part == 0) {
            let q = (pos - r.min) / r.size();
            if let Some((xyz, m)) = frame.pick(q.x, q.y) {
                let xyz = std::array::from_fn::<usize, 3, _>(|i| {
                    (xyz[i].floor() as usize).min(self.slice.dims(&ws.v)[i] - 1)
                });
                if resp.secondary_clicked() && !self.pending && m != 0 && m != 14 {
                    self.picked = Some((xyz, m));
                    self.play = None;
                }
                if resp.clicked() && !self.pending && ui.input(|i| i.modifiers.shift) {
                    self.play = None;
                    self.sequence.trace = Some(xyz);
                    self.probe = Some(xyz);
                    self.review.marker = Some(xyz);
                } else if resp.clicked()
                    && !self.pending
                    && (self.ab.is_none() || self.tab == 2 || ui.input(|i| i.modifiers.alt))
                {
                    if self.tab == 2 || ui.input(|i| i.modifiers.alt) {
                        self.tab = 2;
                        self.reveal_layer = true;
                        if self.ab.is_some() {
                            self.set_line(None);
                            self.slice.axis = 1;
                        }
                    }
                    self.probe = Some(xyz);
                    self.review.marker = Some(xyz);
                    self.slice.pos = xyz[self.slice.axis]
                }
                let [x, y, z] = ws.v.position_nm(xyz);
                txt(
                    &p,
                    r.left_top() + vec2(14., if self.mode == 1 { 52. } else { 9. }),
                    Align2::LEFT_TOP,
                    format!(
                        "{}    X {x}    Y {y}    Z {z} nm",
                        ws.v.materials.name(m as usize)
                    ),
                    12.,
                    true,
                    INK,
                )
            }
        }
        if scroll.abs() >= 0.1 {
            ui.ctx().request_repaint()
        }
    }
    fn section(&mut self, ui: &mut Ui, r: Rect, ws: &mut Workspace) {
        let v = &ws.v;
        let s = Plane {
            s: self.slice,
            ab: self.ab,
        };
        let [du, dv] = s.spacing(v);
        let pitch = du / dv;
        let (nx, mut ny) = s.size(v);
        if let Some((old, _)) = &self.reference {
            ny = ny.max(s.size(old).1)
        }

        let body = r.shrink2(vec2(12., 0.));
        let plot = Rect::from_min_max(body.min + vec2(42., 9.), body.max - vec2(12., 54.));
        if plot.height() < 4. {
            return;
        }
        let resp = ui
            .interact(plot, ui.id().with("ruler"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Crosshair);
        if resp.double_clicked() {
            self.section_zoom = 1.;
            self.section_pan = Vec2::ZERO;
            self.points.clear();
            self.report.clear()
        }
        let cleared = resp.secondary_clicked() && !self.points.is_empty();
        if resp.secondary_clicked() {
            self.points.clear();
            self.report.clear()
        }
        if !self.direct.dragging(ui) {
            self.section_pan += resp.drag_delta();
        }
        if let Some(pos) = resp.hover_pos() {
            let old = self.section_zoom;
            self.section_zoom =
                (old * (ui.input(|i| i.smooth_scroll_delta.y) * 0.004).exp()).clamp(1., 200.);
            self.section_pan +=
                (pos - plot.center() - self.section_pan) * (1. - self.section_zoom / old)
        }
        let scale =
            (plot.width() / (nx as f32 * pitch)).min(plot.height() / ny as f32) * self.section_zoom;
        let size = vec2(nx as f32 * pitch, ny as f32) * scale;
        let max = (size - plot.size()).max(Vec2::ZERO) * 0.5;
        self.section_pan = self.section_pan.clamp(-max, max);
        let img = Rect::from_center_size(plot.center() + self.section_pan, size);
        let p = ui.painter();
        let plot = plot.intersect(img.expand(12.));
        let clipped = p.with_clip_rect(plot);
        let step = nice(80. * dv / scale);
        let interval = step / dv * scale;
        let xmin = ((plot.left() - img.left()) / interval).ceil().max(0.) as usize;
        let xmax = ((plot.right().min(img.right()) - img.left()) / interval).round() as usize;
        let ymin = ((img.bottom() - plot.bottom()) / interval).ceil().max(0.) as usize;
        let ymax = ((img.bottom() - plot.top().max(img.top())) / interval).round() as usize;
        let [ox, oy] = if s.ab.is_some() {
            [0., 0.]
        } else {
            let [x, y, z] = v.position_nm([0; 3]);
            match s.s.axis {
                0 => [y, z],
                1 => [x, z],
                _ => [x, y],
            }
        };
        for i in xmin..=xmax {
            let x = img.left() + i as f32 * interval;
            if x > img.right() + 0.5 || x > plot.right() + 0.5 {
                continue;
            }
            line(&clipped, pos2(x, plot.top()), pos2(x, plot.bottom()), SOFT);
            txt(
                p,
                pos2(x, plot.bottom() + 4.),
                Align2::CENTER_TOP,
                format!("{:.1}", ox + i as f32 * step),
                11.,
                false,
                MUTED,
            )
        }
        for i in ymin..=ymax {
            let y = img.bottom() - i as f32 * interval;
            if y < img.top() - 0.5 || y < plot.top() - 0.5 {
                continue;
            }
            line(&clipped, pos2(plot.left(), y), pos2(plot.right(), y), SOFT);
            txt(
                p,
                pos2(plot.left() - 6., y),
                Align2::RIGHT_CENTER,
                format!("{:.1}", oy + i as f32 * step),
                11.,
                false,
                MUTED,
            )
        }
        // Render at screen resolution, including when the full section exceeds texture limits.
        let win = img.intersect(plot);
        let tex_size =
            vec2(win.width().ceil(), win.height().ceil()) * ui.ctx().pixels_per_point().min(2.);
        let screen = [(tex_size.x as usize).max(1), (tex_size.y as usize).max(1)];
        let key = (
            s,
            self.reference.is_some(),
            win.min - img.min,
            win.size(),
            scale,
            screen,
        );
        if ws.section.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut tex = ColorImage::new(screen, Color32::TRANSPARENT);
            use rayon::prelude::*;
            let reference = self.reference.as_ref().map(|(v, _)| v);
            tex.pixels
                .par_chunks_mut(screen[0])
                .with_min_len(24)
                .enumerate()
                .for_each(|(y, row)| {
                    let j = (((img.bottom()
                        - win.top()
                        - (y as f32 + 0.5) * win.height() / screen[1] as f32)
                        / scale) as usize)
                        .min(ny - 1);
                    for (x, pixel) in row.iter_mut().enumerate() {
                        let i = (((win.left() - img.left()
                            + (x as f32 + 0.5) * win.width() / screen[0] as f32)
                            / (scale * pitch)) as usize)
                            .min(nx - 1);
                        let m = s.raw(v, i, j);
                        if let Some(old) = reference {
                            let prior = s.raw(old, i, j);
                            *pixel = live::difference(prior, m);
                        } else if m != 0 && s.s.visible(m) != 0 {
                            *pixel = v.materials.color(m)
                        }
                    }
                });
            ws.section = Some((
                key,
                ui.ctx()
                    .load_texture("section", tex, TextureOptions::NEAREST),
            ));
        }
        clipped.image(
            ws.section.as_ref().unwrap().1.id(),
            win,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            WHITE,
        );
        if self.ab.is_some() || self.slice.axis < 2 {
            self.edit_boundary(ui, &resp, v, scale, |pt| {
                img.contains(pt).then(|| {
                    s.xyz(
                        (((pt.x - img.left()) / (scale * pitch)) as usize).min(nx - 1),
                        (((img.bottom() - pt.y) / scale) as usize).min(ny - 1),
                    )
                })
            });
        }
        let mut text = if self.tab == 2 {
            "한 점을 클릭해 수직 적층 확인"
        } else if r.width() < 390. {
            "두 점 측정 · 우클릭 초기화/공정"
        } else {
            "Ctrl+드래그 높이 조절  ·  Shift+클릭 공정 찾기"
        }
        .to_owned();
        if let Some(pos) = resp.hover_pos().filter(|p| img.contains(*p)) {
            let x = ((pos.x - img.left()) / (scale * pitch))
                .floor()
                .clamp(0., nx as f32 - 1.) as usize;
            let y = ((img.bottom() - pos.y) / scale)
                .floor()
                .clamp(0., ny as f32 - 1.) as usize;
            let (m, width, height) = s.span(v, x, y);
            if resp.secondary_clicked() && !cleared && !self.pending && m != 0 && m != 14 {
                self.picked = Some((s.xyz(x, y), m));
                self.play = None;
            }
            text = format!(
                "{}{}   ·   가로 {:.2} nm    세로 {:.2} nm    ·    원본 기준",
                v.materials.name(m as usize),
                if m != 0 && s.s.visible(m) == 0 {
                    " (숨김)"
                } else {
                    ""
                },
                width,
                height
            );
            if r.width() < 390. {
                text = format!(
                    "{}  {width:.1} × {height:.1} nm",
                    v.materials.name(m as usize)
                );
            }
            if m == 0 && s.ab.is_none() && s.s.axis < 2 {
                if let Some(hole) = crate::inspect::opening_axis(v, x, s.s.pos, s.s.axis == 0) {
                    let [a, b, c] = hole.cd;
                    if y as f32 * v.unit >= hole.floor
                        && (y as f32 * v.unit) < hole.depth + hole.floor
                    {
                        text = format!(
                            "상·중·하 CD  {a:.1} / {b:.1} / {c:.1}    깊이 {:.1} nm",
                            hole.depth
                        );
                    }
                }
            }
            line(
                &clipped,
                pos2(pos.x, plot.top()),
                pos2(pos.x, plot.bottom()),
                INK,
            );
            line(
                &clipped,
                pos2(plot.left(), pos.y),
                pos2(plot.right(), pos.y),
                INK,
            );
            if resp.clicked() && !resp.double_clicked() && !self.pending {
                let xyz = s.xyz(x, y);
                self.probe = Some(xyz);
                if ui.input(|i| i.modifiers.shift) && m != 0 {
                    self.play = None;
                    self.sequence.trace = Some(xyz);
                } else if self.tab == 2 || ui.input(|i| i.modifiers.alt) {
                    self.tab = 2;
                    self.reveal_layer = true;
                    self.points.clear();
                    self.review.marker = Some(xyz);
                    ui.ctx().request_repaint();
                } else {
                    if self.points.len() == 2 {
                        self.points.clear()
                    }
                    self.report.clear();
                    self.review.marker = Some(xyz);
                    ui.ctx().request_repaint();
                    self.point_cells[self.points.len()] = [x, y];
                    self.points.push([
                        ((pos.x - img.left()) / (scale * pitch)).round(),
                        ((img.bottom() - pos.y) / scale).round(),
                    ])
                }
            }
        }
        let at = |a: [f32; 2]| img.left_bottom() + vec2(a[0] * pitch, -a[1]) * scale;
        if self.tab == 2 && s.ab.is_none() {
            if let Some([x, y, z]) = self.probe.filter(|pt| pt[s.s.axis] == s.s.pos) {
                if s.s.axis != 2 {
                    let u = if s.s.axis == 1 { x } else { y } as f32 + 0.5;
                    let a = at([u, 0.]);
                    let b = at([u, ny as f32]);
                    clipped.line_segment([a, b], Stroke::new(3., WHITE));
                    clipped.line_segment([a, b], Stroke::new(1.4, BLUE));
                } else if z == s.s.pos {
                    clipped.circle_stroke(
                        at([x as f32 + 0.5, y as f32 + 0.5]),
                        7.,
                        Stroke::new(2., BLUE),
                    );
                }
            }
        }
        if let Some(([x, y, w, h], _)) = self.focus.target.filter(|_| s.ab.is_none()) {
            let bounds = match s.s.axis {
                0 if (x..x + w).contains(&s.s.pos) => Some([y, 0, y + h, ny]),
                1 if (y..y + h).contains(&s.s.pos) => Some([x, 0, x + w, ny]),
                2 => Some([x, y, x + w, y + h]),
                _ => None,
            };
            if let Some([a, b, c, d]) = bounds {
                let roi = Rect::from_two_pos(at([a as f32, b as f32]), at([c as f32, d as f32]));
                clipped.rect_stroke(roi, 0, Stroke::new(1.6, BLUE), StrokeKind::Inside);
                txt(
                    &clipped,
                    roi.left_top() + vec2(4., 4.),
                    Align2::LEFT_TOP,
                    "ROI",
                    11.,
                    true,
                    BLUE,
                );
            }
        }
        if let Some([x, y, z]) = self
            .review
            .marker
            .filter(|pt| s.ab.is_none() && pt[s.s.axis] == s.s.pos)
        {
            let q = at([
                if s.s.axis == 0 { y } else { x } as f32 + 0.5,
                if s.s.axis == 2 { y } else { z } as f32 + 0.5,
            ]);
            clipped.circle_stroke(q, 8., Stroke::new(3., WHITE));
            clipped.circle_stroke(q, 8., Stroke::new(1.8, Color32::RED));
        }
        for &a in &self.points {
            clipped.circle(at(a), 4., BLUE, Stroke::new(1.5, WHITE));
        }
        if let [a, b] = self.points.as_slice() {
            let dist = (at(*a) - at(*b)) / scale * dv;
            clipped.line_segment([at(*a), at(*b)], Stroke::new(2., INK));
            text = format!(
                "거리 {:.2} nm     ·     가로 {} nm     세로 {} nm     ·     우클릭 초기화",
                dist.length(),
                (a[0] - b[0]).abs() * dv * pitch,
                (a[1] - b[1]).abs() * dv
            );
            if r.width() < 500. {
                text = format!(
                    "거리 {:.2} nm  ·  {:.1} × {:.1} nm",
                    dist.length(),
                    dist.x.abs(),
                    dist.y.abs()
                );
            }
        }
        txt(
            p,
            body.center_bottom() - vec2(0., 9.),
            Align2::CENTER_BOTTOM,
            text,
            12.,
            false,
            if self.points.is_empty() { MUTED } else { BLUE },
        )
    }
    fn export(&mut self, v: &Volume) {
        let Some(path) = dialog(Some("section.csv"), "csv") else {
            return;
        };
        let plane = Plane {
            s: self.slice,
            ab: self.ab,
        };
        let (nx, ny) = plane.size(v);
        use std::io::Write;
        let result = || -> std::io::Result<()> {
            let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
            writeln!(f, "\u{feff}X_nm,Y_nm,Z_nm,material")?;
            for y in 0..ny {
                for x in 0..nx {
                    let [px, py, pz] = v.position_nm(plane.xyz(x, y));
                    let m = plane.raw(v, x, y);
                    writeln!(f, "{},{},{},{}", px, py, pz, v.materials.name(m as usize))?
                }
            }
            f.flush()
        };
        self.message(
            result()
                .map(|_| "원본 단면 CSV 저장 완료".into())
                .map_err(|e| e.to_string()),
        )
    }
    fn dialogs(&mut self, ctx: &Context) {
        if self.confirm.is_some() {
            Modal::new("confirm".into()).show(ctx, |ui| {
                ui.label(title("변경 사항을 저장할까요?"));
                ui.horizontal(|ui| {
                    if button(ui, "돌아가기", false).clicked() {
                        self.confirm = None
                    }
                    if button(ui, "저장 안 함", false).clicked()
                        || button(ui, "저장 후 계속", true).clicked() && self.save()
                    {
                        if let Some(a) = self.confirm.take() {
                            self.apply(a)
                        }
                    }
                });
            });
            return;
        }
        self.composer_dialog(ctx);
        if self.grid {
            let modal = Modal::new("grid".into()).show(ctx, |ui| {
                ui.set_max_height(ctx.screen_rect().height() - 72.);
                ScrollArea::vertical()
                    .max_height(ctx.screen_rect().height() - 72.)
                    .show(ui, |ui| self.grid_panel(ui));
            });
            if modal.should_close() {
                self.grid = false
            }
        }
        if let Some(i) = self.mask {
            self.play = None;
            let ed = self
                .editor
                .get_or_insert_with(|| editor::Editor::new(&self.p, i));
            match ed.show(ctx, &self.p, self.index) {
                editor::Outcome::Apply(next, cut) => {
                    if let Some((axis, xy)) = cut {
                        if self.p == *next {
                            if let Some(w) = &self.view {
                                let [x, y] = xy;
                                let z = w.v.col(x, y).len().saturating_sub(1);
                                self.through(axis, [x, y, z]);
                                self.reveal_layer = true;
                            }
                        } else {
                            self.pending_cut = Some((axis, xy));
                        }
                    }
                    self.p = *next;
                    self.mask = None;
                    self.editor = None;
                    self.last_edit = Instant::now() - Duration::from_secs(1);
                }
                editor::Outcome::Cancel => {
                    self.mask = None;
                    self.editor = None;
                }
                editor::Outcome::Editing => {}
            }
        }
        if self.help {
            let modal=Modal::new("guide".into()).show(ctx,|ui|{
                ui.set_width(485.);
                ui.label(title("NanoFab Studio 사용법"));
                ScrollArea::vertical().max_height(ctx.screen_rect().height()-165.).show(ui,|ui|{
                    for t in ["최종 고정은 마지막 결과를 유지합니다. 전후 비교는 직전 단계와 비교합니다.","3D·단면 Ctrl+세로 드래그로 목표 높이를 지정하고 조건을 탐색합니다. 우클릭하면 공정을 추가합니다. Shift+클릭하면 해당 위치의 재료가 마지막으로 바뀐 공정을 찾습니다.","A 공정 추가    Ctrl+D 단계 복제    공정 행 우클릭으로 빠른 편집","Ctrl+K로 기능과 공정을 검색합니다. Ctrl+F는 단계만 찾습니다. 번호, 재료명, 마스크 이름을 입력하세요.","M 마스크 편집    Shift+M 새 마스크    G 격자    F 화면 맞춤    B 단면 비교","1 분할    2 3D    3 단면    4 사분할    좌우 공정 이동    위아래 단면 이동    Shift와 함께 10칸","L 층 정보 또는 Alt+클릭으로 한 지점의 두께를 봅니다. 층을 누르면 XY 평면이 열립니다.","마스크 편집의 자동 확장을 켜고 도면 밖으로 그리세요. 적용하면 하늘색 영역이 추가되고 적층 높이도 자동으로 커집니다.","분할 화면의 가운데 선을 끌어 폭을 조절합니다. 더블클릭하면 반반으로 복원됩니다.","마스크 편집에서 사각형이나 원을 그리거나 배선과 다각형을 여러 번 클릭해 완성합니다. 선택 후 배열 복제로 반복 배치합니다.","구조 분석에서 평면도의 두 점을 찍어 자유 단면을 열고, 기준 단계를 고정해 단면 변화를 확인합니다.","공정 목록에서 Ctrl·Shift 클릭으로 여러 단계를 선택합니다. 일괄 편집에서 그룹을 지정하거나 표를 붙여 넣습니다.","3D를 드래그해 회전하고 오른쪽 버튼으로 이동합니다. Shift를 누른 채 드래그하면 직교 단면을 옮깁니다.","단면에서 휠로 확대하고 드래그로 이동합니다. 두 점을 찍으면 격자 경계 사이의 거리를 잽니다. 우클릭으로 지웁니다.","재료를 클릭해 숨기거나 우클릭해 한 가지만 표시합니다. 숨긴 재료도 원본 계측과 CSV에 포함됩니다.","Ctrl+O 열기    Ctrl+S 저장    Ctrl+Shift+S 다른 이름    Ctrl+Z 취소","이 앱은 격자 기반 구조 모델입니다. 구조 분석에서 실측 치수를 대조할 수 있습니다. 전기 특성과 장비 물리는 계산하지 않습니다."] {ui.label(t);ui.add_space(4.);}
                });
                if button(ui,"확인",true).clicked(){self.help=false;}
            });
            if modal.should_close() {
                self.help = false
            }
        }
    }
}
fn mask_canvas(ui: &mut Ui, m: &Mask, d: &Die, s: &Step, height: f32) -> Response {
    let (wrap, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let r = conditions::applied_mask(ui, wrap, m, d, s);
    ui.interact(r, ui.id().with("mask_canvas"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Crosshair)
}
fn paint_mask(ui: &Ui, wrap: Rect, m: &Mask, d: &Die) -> Rect {
    let scale = ((wrap.width() - 8.) / d.w as f32).min((wrap.height() - 6.) / d.d as f32);
    let r = Rect::from_center_size(wrap.center(), vec2(d.w as f32, d.d as f32) * scale);
    ui.painter().rect_filled(wrap, 8, SOFT);
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
    p.rect_filled(r, 1, Color32::from_rgb(228, 233, 241));
    for i in 1..10 {
        let a = i as f32 * 0.1;
        line(
            &p,
            r.left_top() + vec2(a * r.width(), 0.),
            r.left_bottom() + vec2(a * r.width(), 0.),
            SOFT,
        );
        line(
            &p,
            r.left_top() + vec2(0., a * r.height()),
            r.right_top() + vec2(0., a * r.height()),
            SOFT,
        )
    }
    let at = |x: f32, y: f32| r.left_bottom() + vec2(x, -y) * scale;
    for &[x, y, a, b] in &m.rects {
        p.rect_filled(
            Rect::from_two_pos(at(x as f32, y as f32), at(a as f32, b as f32)),
            1,
            BLUE,
        );
    }
    for &[x, y, rad] in &m.circles {
        p.circle_filled(at(x, y), rad * scale, BLUE);
    }
    editor::preview_paths(&p, m, r, scale);
    r
}
fn nice(value: f32) -> f32 {
    let k = 10f32.powf(value.log10().floor());
    let v = value / k;
    k * if v < 1.6 {
        1.
    } else if v < 3.5 {
        2.
    } else if v < 7.5 {
        5.
    } else {
        10.
    }
}
fn downsample(src: ColorImage, factor: f32) -> ColorImage {
    if factor >= 0.95 {
        return src;
    }
    use rayon::prelude::*;
    let [w, h] = src.size;
    let nw = (w as f32 * factor).round().max(1.) as usize;
    let nh = (h as f32 * factor).round().max(1.) as usize;
    let mut out = ColorImage::new([nw, nh], WHITE);
    out.pixels
        .par_chunks_mut(nw)
        .enumerate()
        .for_each(|(y, row)| {
            let a = y * h / nh;
            let b = ((y + 1) * h / nh).saturating_sub(1);
            for (x, c) in row.iter_mut().enumerate() {
                let i = x * w / nw;
                let j = ((x + 1) * w / nw).saturating_sub(1);
                let pix = [
                    src.pixels[a * w + i],
                    src.pixels[a * w + j],
                    src.pixels[b * w + i],
                    src.pixels[b * w + j],
                ];
                let avg = |k: usize| {
                    ((pix[0][k] as u16 + pix[1][k] as u16 + pix[2][k] as u16 + pix[3][k] as u16)
                        / 4) as u8
                };
                *c = Color32::from_rgb(avg(0), avg(1), avg(2))
            }
        });
    out
}
