// Drive the same egui widgets as the inspector, one keystroke per frame.
// Replacing a whole value at once misses the transient one-digit slider range.
use super::*;

fn frame(ctx: &Context, p: &mut Project, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 800.))),
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let s = &mut p.steps[1];
                let c = control::Control::get(s, 1.);
                ui.horizontal(|ui| appearance::quick_value(ui, s, c));
                conditions::basic(ui, &p.materials, s, 1., None);
            });
        },
    )
}

fn click(ctx: &Context, p: &mut Project, pos: Pos2) {
    for pressed in [true, false] {
        frame(
            ctx,
            p,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    frame(ctx, p, vec![]);
}

fn edit(op: &str, pinned: bool) {
    let ctx = Context::default();
    style(&ctx);
    let mut p = example(4);
    p.die = Die {
        w: 16,
        d: 16,
        unit: 1.,
        ..Default::default()
    };
    p.steps[0].nm = 50.;
    let (key, initial, typed) = if op == "ald" {
        ("cycles", 200., "100")
    } else {
        ("timeSec", 12., "16")
    };
    let mut step = Step::new(op, if op == "ald" { 2 } else { 1 }, 20., -1);
    step.params.insert("physics".into(), 1.);
    step.params.insert(key.into(), initial);
    if op != "ald" {
        // Flat silicon reference, 1 nm per second.
        step.params.insert("rateNm".into(), 60.);
        step.params.insert("coneDeg".into(), 0.);
    }
    p.steps.extend([step, Step::new("deposit", 4, 3., -1)]);
    p.validate().unwrap();
    let mut engine = Engine::default();
    let before = engine.run(&p, 2).unwrap();
    let out = frame(&ctx, &mut p, vec![]);
    let pos = out
        .shapes
        .iter()
        .find_map(|shape| {
            let Shape::Text(t) = &shape.shape else {
                return None;
            };
            let text = t.galley.text();
            let value = text.split_whitespace().next()?.parse::<f32>().ok()?;
            (value == initial && text.contains(' ') == pinned)
                .then(|| t.pos + t.galley.size() * 0.5)
        })
        .expect("numeric editor");
    click(&ctx, &mut p, pos);
    assert!(ctx.wants_keyboard_input());
    for (i, digit) in typed.char_indices() {
        frame(&ctx, &mut p, vec![Event::Text(digit.to_string())]);
        let expected = typed[..=i].parse::<f32>().unwrap();
        assert_eq!(
            p.steps[1].params[key], expected,
            "{op}, pinned={pinned}, digit {i}"
        );
    }
    let target = typed.parse::<f32>().unwrap();
    let preview = image(&p, 1, &mut engine, None, false, |_, _| {}).unwrap();
    click(&ctx, &mut p, pos2(16., 760.));
    assert!(!ctx.wants_keyboard_input());
    assert_eq!(p.steps[1].params[key], target);
    let after = frame(&ctx, &mut p, vec![]);
    for is_pinned in [false, true] {
        assert!(
            after.shapes.iter().any(|shape| {
                let Shape::Text(t) = &shape.shape else {
                    return false;
                };
                let text = t.galley.text();
                text.contains(' ') == is_pinned
                    && text
                        .split_whitespace()
                        .next()
                        .and_then(|n| n.parse::<f32>().ok())
                        == Some(target)
            }),
            "display after losing focus, {op}, pinned={is_pinned}"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reopen.json");
    documents::write_project(&path, &p).unwrap();
    let (reopened, _) = documents::read_project(&path).unwrap();
    assert_eq!(reopened.steps[1].params[key], target);
    let mut fresh = Engine::default();
    let applied = fresh.run(&reopened, 1).unwrap();
    assert_eq!(preview.volume.stats(), applied.stats());
    assert_eq!(applied.height(), if op == "ald" { 60 } else { 34 });
    let next = engine.run(&p, 2).unwrap();
    assert_ne!(next.stats(), before.stats());
    assert_eq!(next.stats(), fresh.run(&reopened, 2).unwrap().stats());
    assert_eq!(next.height(), applied.height() + 3);
}

#[test]
fn typed_etch_and_hole_times_survive_blur_preview_and_reopen() {
    for op in ["etch", "hole"] {
        for pinned in [false, true] {
            edit(op, pinned);
        }
    }
}

#[test]
fn typed_ald_cycles_survive_blur_preview_and_reopen() {
    for pinned in [false, true] {
        edit("ald", pinned);
    }
}
