use super::*;

fn slab() -> Project {
    let mut p = example(4);
    p.die = Die {
        w: 80,
        d: 16,
        unit: 1.,
        ..Default::default()
    };
    p.steps[0].nm = 50.;
    p.masks = vec![Mask {
        name: "window".into(),
        rects: vec![[20, 0, 60, 16]],
        ..Default::default()
    }];
    p
}
fn trench() -> Project {
    let mut p = slab();
    p.steps.push(Step::new("etch", 1, 30., 0));
    p
}
fn run(p: &Project) -> Arc<Volume> {
    p.validate().unwrap();
    Engine::default().run(p, p.steps.len() - 1).unwrap()
}
fn recipe(op: &str, nm: f32, mode: f32) -> Step {
    let mut s = composer::preset(op, true);
    s.nm = nm;
    if s.physics() > 0 {
        s.params.insert("physics".into(), mode);
        s.params.remove("timeSec");
    }
    s
}

#[test]
fn nand_32_half_nm_default_deposit() {
    let mut p = Project::automatic_example(2).resampled(0.5).unwrap();
    let mut engine = Engine::default();
    let end = p.steps.len();
    let original = engine.run(&p, end - 1).unwrap();
    p.steps.push(composer::preset("deposit", true));
    let start = Instant::now();
    let v = engine.run(&p, end).unwrap();
    eprintln!("NAND 32 · 0.5 nm · 20 nm 기본 증착 {:?}", start.elapsed());
    assert_eq!((v.w, v.d, v.height()), (1000, 780, 990));
    assert_eq!(v.stats()[2], 389_159_340);
    assert_eq!(v.col(100, 150).len(), 190); // channel floor
    assert_eq!(v.col(94, 150).len(), 933); // coated sidewall
    assert_eq!(v.col(95, 150).len(), 190); // opening
    for (old, new) in original.ids.iter().zip(&v.ids) {
        let before = &original.stacks[*old as usize];
        let after = &v.stacks[*new as usize];
        assert!(after.starts_with(before));
        assert!(after[before.len()..].iter().all(|&m| m == 2));
    }
}

#[test]
fn new_deposit_coats_trench_and_rounds_convex_edge() {
    let mut p = trench();
    p.steps.push(recipe("deposit", 10., 1.));
    let v = run(&p);
    assert_eq!(v.col(5, 8).len(), 60);
    assert_eq!(v.col(40, 8).len(), 30);
    assert_eq!(v.at(29, 8, 36), 2, "side wall at 10 nm");
    assert_eq!(v.at(30, 8, 36), 0);
    assert_eq!(v.at(25, 8, 56), 2);
    assert_eq!(v.at(27, 8, 57), 0);
}
#[test]
fn mixed_rates_charge_each_film_its_own_time() {
    for mode in [1., 2.] {
        let mut p = slab();
        p.steps.push(Step::new("deposit", 2, 4., -1));
        let mut s = recipe("multi", 20., mode);
        s.params.insert("seconds".into(), 5.);
        s.rates.insert("2".into(), 60.);
        s.rates.insert("1".into(), 600.);
        p.steps.push(s);
        assert_eq!(run(&p).col(40, 8).len(), 40, "mode {mode}");
        // Interrupt 1/4 nm before the transition, then expose for 1.25 s.
        // The new surface still receives exactly 1 s, even if one substep
        // spans the boundary and the next film etches ten times faster.
        p.steps[2].params.insert("seconds".into(), 3.75);
        let partial = run(&p);
        assert_eq!(partial.at(40, 8, 50), 2);
        assert!((partial.front_nm(40, 8) - 50.25).abs() < 0.001);
        let mut next = p.steps[2].clone();
        next.params.insert("seconds".into(), 1.25);
        p.steps.push(next);
        let resumed = run(&p);
        assert!((resumed.front_nm(40, 8) - 40.).abs() < 0.001);
    }
}

#[test]
fn saturated_film_follows_the_corner_radius() {
    for mode in [2., 1.] {
        let mut p = trench();
        let mut s = recipe("ald", 10., mode);
        s.params.insert("cycles".into(), 100.);
        p.steps.push(s);
        let v = run(&p);
        let heights = (20..31).map(|x| v.col(x, 8).len()).collect::<Vec<_>>();
        println!("ald {mode} {heights:?}");
        assert_eq!(v.height(), 60);
        for x in 20..30 {
            let dx = (x - 19) as f32;
            assert_eq!(v.col(x, 8), v.col(79 - x, 8));
            let ideal = (100. - dx * dx).sqrt();
            for z in 50..60 {
                let d = dx.hypot((z - 49) as f32);
                if (d - 10.).abs() > 0.51 {
                    assert_eq!(
                        v.at(x, 8, z),
                        if d < 10. { 2 } else { 0 },
                        "mode {mode} x {x} z {z} {ideal} {heights:?}"
                    );
                }
            }
        }
    }
}
#[test]
fn dry_and_wet_window() {
    for mode in [1., 2.] {
        for op in ["etch", "wet", "release"] {
            let mut p = slab();
            let mut s = recipe(op, 10., mode);
            s.mat = 1;
            s.mask = 0;
            s.params.insert("stick".into(), 0.);
            if op == "etch" {
                s.params.insert("coneDeg".into(), 0.);
                s.params.insert("chemical".into(), 0.);
            }
            p.steps.push(s);
            let v = run(&p);
            println!(
                "{op} {mode} heights {:?}",
                (8..24).map(|x| v.col(x, 8).len()).collect::<Vec<_>>()
            );
            assert_eq!(v.col(40, 8).len(), 40);
            assert_eq!(v.col(5, 8).len(), 50);
            assert_eq!(v.at(15, 8, 45), if op == "etch" { 1 } else { 0 });
            assert_eq!(v.at(12, 8, 42), 1);
            for x in 0..40 {
                assert_eq!(v.col(x, 8), v.col(79 - x, 8), "{op} {mode} {x}");
            }
        }
    }
}
#[test]
fn epi_needs_an_exposed_seed_within_reach() {
    let mut p = slab();
    // A 2 nm Si seed on a raised nitride mesa, surrounded by oxide.
    p.steps.extend([
        Step::new("deposit", 2, 2., -1),
        Step::new("deposit", 6, 20., 0),
        Step::new("deposit", 1, 2., 0),
        recipe("epi", 6., 1.),
    ]);
    let v = run(&p);
    assert_eq!(v.at(19, 8, 74), 3);
    assert_eq!(v.at(19, 8, 55), 0, "no seed anywhere near the foot");
    assert_eq!(v.at(13, 8, 73), 0);
    // Bury the upper face. The two exposed sidewalls must remain active.
    p.steps.insert(4, Step::new("deposit", 2, 3., 0));
    let v = run(&p);
    assert_eq!(v.at(19, 8, 73), 3);
    assert_eq!(v.at(60, 8, 73), 3);
    assert_eq!(v.at(40, 8, 77), 0);
}
#[test]
fn film_profiles_and_spacer_on_the_same_trench() {
    for op in [
        "ald",
        "coat",
        "cvd",
        "pvd",
        "metal",
        "selective",
        "oxide",
        "spacer",
    ] {
        let mut p = trench();
        let mut s = recipe(op, 10., 1.);
        if op == "oxide" {
            s.params.insert("timeSec".into(), 550.);
        }
        let mat = s.mat;
        p.steps.push(s);
        let v = run(&p);
        let top = v.col(4, 8).len() - 50;
        let floor = v.col(40, 8).len() - 20;
        let side = (20..40).take_while(|&x| v.at(x, 8, 36) == mat).count();
        println!("{op} outer {top} side {side} inner {floor}");
        match op {
            "spacer" => {
                assert_eq!((top, floor), (0, 0));
                assert!((9..=10).contains(&side));
            }
            "cvd" => {
                assert_eq!(top, 10);
                assert!(0 < floor && floor < side && side < top);
            }
            "pvd" => {
                assert_eq!(top, 10);
                assert!(0 < side && side < floor && floor <= top);
            }
            "oxide" => {
                assert_eq!((top, side, floor), (6, 6, 6));
                assert_eq!(v.at(15, 8, 36), 1);
                assert_eq!(v.at(16, 8, 36), 2);
            }
            "metal" => {
                assert_eq!(top, 10);
                assert!(side > 0 && floor >= top);
            }
            _ => assert_eq!((top, side, floor), (10, 10, 10), "{op}"),
        }
    }
}
#[test]
fn pr_opening_dry_etch_stop_and_strip() {
    for op in ["etch", "hole"] {
        for negative in [false, true] {
            let mut p = slab();
            let mut develop = recipe("develop", 1., 1.);
            develop.negative = negative;
            let mut cut = recipe(op, 16., 1.);
            cut.params.extend([
                ("stopMat".into(), 1.),
                ("timeSec".into(), 16.),
                ("rateNm".into(), 60.),
                ("coneDeg".into(), 0.),
                ("chemical".into(), 0.),
                ("stick".into(), 0.),
            ]);
            p.steps.extend([
                recipe("deposit", 12., 1.),
                recipe("resist", 10., 1.),
                recipe("expose", 1., 1.),
                develop,
                cut,
                recipe("ash", 1., 1.),
            ]);
            let v = run(&p);
            for x in 0..80 {
                let open = (20..60).contains(&x) != negative;
                assert_eq!(
                    v.col(x, 8).len(),
                    if open { 50 } else { 62 },
                    "{op} x={x} tone={negative}"
                );
                assert_eq!(v.at(x, 8, 49), 1);
                assert_eq!(v.at(x, 8, 50), if open { 0 } else { 2 });
            }
            assert_eq!(v.stats()[9] + v.stats()[14], 0);
        }
    }
}
#[test]
fn pr_breakthrough_charges_the_resist_before_the_wafer() {
    for mode in [1., 2.] {
        let mut p = slab();
        let mut cut = recipe("etch", 12., mode);
        cut.mat = 1;
        cut.params.extend([
            ("prRatio".into(), 2.),
            ("rateNm".into(), 60.),
            ("timeSec".into(), 12.),
            ("coneDeg".into(), 0.),
            ("chemical".into(), 0.),
            ("stick".into(), 0.),
        ]);
        p.steps.extend([recipe("resist", 4., 1.), cut]);
        assert_eq!(run(&p).col(40, 8).len(), 46, "mode {mode}");
    }
}
#[test]
fn basic_deposit_on_nitride_mask_edge_and_legacy_replay() {
    let mut p = slab();
    p.steps.push(Step::new("deposit", 6, 2., -1));
    let mut s = recipe("deposit", 10., 1.);
    s.mask = 0;
    p.steps.push(s);
    let mut e = Engine::default();
    let v = e.run(&p, 2).unwrap();
    assert_eq!(v.col(40, 8).len(), 62);
    assert_eq!(v.col(14, 8).len(), 60);
    assert_eq!(v.col(10, 8).len(), 52);
    p.steps[2].params.remove("lateralPct");
    let legacy = e.run(&p, 2).unwrap();
    assert_eq!(legacy.col(14, 8).len(), 52);
    assert_eq!(legacy.col(40, 8).len(), 62);
}
#[test]
fn edited_preview_replay_and_following_etch_keep_sidewall() {
    let mut p = trench();
    p.steps.push(recipe("deposit", 8., 1.));
    let mut engine = Engine::default();
    let old = engine.run(&p, 2).unwrap();
    assert_eq!(old.at(29, 8, 36), 0);
    p.steps[2].nm = 10.;
    let preview = image(&p, 2, &mut engine, None, false, |_, _| {}).unwrap();
    assert_eq!(preview.volume.at(29, 8, 36), 2);
    let mut cut = recipe("etch", 10., 1.);
    cut.params.extend([
        ("rateNm".into(), 60.),
        ("timeSec".into(), 10.),
        ("chemical".into(), 0.),
        ("stick".into(), 0.),
        ("coneDeg".into(), 0.),
    ]);
    p.steps.push(cut);
    let saved: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    let mut fresh = Engine::default();
    let applied = fresh.run(&saved, 2).unwrap();
    let after = fresh.run(&saved, 3).unwrap();
    let warm = engine.run(&p, 3).unwrap();
    for y in 0..16 {
        for x in 0..80 {
            assert_eq!(preview.volume.col(x, y), applied.col(x, y));
            assert_eq!(after.col(x, y), warm.col(x, y));
        }
    }
    assert_eq!(after.col(5, 8).len(), 50);
    assert_eq!(after.col(40, 8).len(), 20);
    assert_eq!(after.at(29, 8, 36), 2);
}

#[test]
fn uniform_supply_limit_has_no_corner_pileup() {
    for op in ["cvd", "metal"] {
        let mut p = trench();
        let mut s = recipe(op, 10., 2.);
        s.params.insert("stick".into(), 0.);
        if op == "metal" {
            s.params.insert("enhance".into(), 0.);
        }
        p.steps.push(s);
        let v = run(&p);
        println!(
            "{op} {:?}",
            (20..31).map(|x| v.col(x, 8).len()).collect::<Vec<_>>()
        );
        assert_eq!(v.height(), 60);
        assert_eq!(v.at(27, 8, 57), 0, "{op}");
        assert_eq!(v.at(25, 8, 56), p.steps[2].mat, "{op}");
    }
}

mod continuity {
    use super::*;

    fn same_section(a: &Volume, b: &Volume) {
        for y in 0..a.d {
            for x in 0..a.w {
                assert_eq!(a.col(x, y), b.col(x, y), "column {x}, {y}");
            }
        }
    }

    #[test]
    fn shipped_examples_preserve_void_growth_and_undercut() {
        let read = |src: &str| serde_json::from_str::<Project>(src).unwrap();
        let closed = run(&read(include_str!("../examples/Closed-Neck.json")));
        assert_eq!(crate::compressed::voids(&closed).unwrap().0, 1952);
        let seed = run(&read(include_str!("../examples/Seed-Continue.json")));
        assert_eq!(seed.height(), 60);
        assert_eq!(seed.at(12, 8, 51), 7);
        assert_eq!(seed.at(12, 8, 59), 0);
        assert!(seed.physics_note.contains("연속 공정 합계"));
        let mut wet = read(include_str!("../examples/Wet-Split.json"));
        let split = run(&wet);
        wet.steps.truncate(2);
        wet.steps[1].params.insert("timeSec".into(), 10.);
        same_section(&split, &run(&wet));
    }

    #[test]
    fn closed_neck_stops_basic_film_within_a_single_step() {
        let mut p = slab();
        p.masks[0].rects = vec![[37, 0, 43, 16]];
        let mut wet = recipe("wet", 12., 1.);
        wet.mat = 1;
        wet.params.insert("stick".into(), 0.);
        p.steps.extend([
            Step::new("deposit", 6, 6., -1),
            Step::new("etch", 6, 6., 0),
            wet,
        ]);
        let initial = run(&p);
        assert_eq!(initial.col(40, 8).len(), 38);
        p.steps.push(recipe("deposit", 3., 1.));
        let sealed = run(&p);
        let trapped = crate::compressed::voids(&sealed).unwrap().0;
        assert!(trapped > 0);
        assert_eq!(sealed.at(40, 8, 53), 2);
        p.steps[4].nm = 10.;
        let one = run(&p);
        assert_eq!(crate::compressed::voids(&one).unwrap().0, trapped);
        assert_eq!(&one.col(40, 8)[38..42], &[2, 2, 2, 0]);
        assert_eq!(one.height(), 66);
        p.steps[4].nm = 3.;
        p.steps.push(recipe("deposit", 7., 1.));
        same_section(&one, &run(&p));
    }

    #[test]
    fn undercut_uses_the_original_mask_when_resumed() {
        for scale in [1, 2] {
            for mode in [1., 2.] {
                let mut p = slab();
                p.die.unit = 1. / scale as f32;
                p.die.w *= scale;
                p.masks[0].rects = vec![[20 * scale, 0, 60 * scale, 16]];
                let mut wet = recipe("wet", 10., mode);
                wet.mat = 1;
                wet.mask = 0;
                wet.params
                    .extend([("timeSec".into(), 10.), ("stick".into(), 0.)]);
                p.steps.push(wet.clone());
                let one = run(&p);
                assert_eq!(one.col(40 * scale, 8).len(), 40 * scale);
                assert_eq!(one.at(14 * scale, 8, 45 * scale), 0);
                p.steps[1].params.insert("timeSec".into(), 4.);
                wet.params.insert("timeSec".into(), 6.);
                wet.name = "second".into();
                p.steps.push(wet);
                let mut e = Engine::default();
                assert_eq!(e.run(&p, 1).unwrap().col(40 * scale, 8).len(), 46 * scale);
                same_section(&one, &e.run(&p, 2).unwrap());
                same_section(&one, &run(&p));
            }
        }
    }

    #[test]
    fn seeded_growth_continues_without_seeding_unrelated_material() {
        for op in ["selective", "epi", "metal"] {
            let mut p = slab();
            let mut film = recipe(op, 4., 1.);
            if op == "selective" {
                film.mat = 7;
            }
            film.params.insert("seedMat".into(), 1.);
            let mut next = film.clone();
            next.nm = 6.;
            next.name = "continue".into();
            p.steps.extend([film, next]);
            let saved: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
            let mut e = Engine::default();
            assert_eq!(e.run(&saved, 1).unwrap().height(), 54);
            assert_eq!(e.run(&saved, 2).unwrap().height(), 60, "{op}");
            assert_eq!(run(&p).height(), 60, "{op}");
            p.steps[2].params.insert("seedMat".into(), 5.);
            assert_eq!(e.run(&p, 2).unwrap().height(), 54, "changed seed {op}");
            p.steps[2].params.insert("seedMat".into(), 1.);
            p.steps[1] = Step::new("deposit", p.steps[2].mat, 4., -1);
            assert_eq!(e.run(&p, 2).unwrap().height(), 54, "unrelated layer {op}");
        }
    }

    #[test]
    fn disabled_rows_and_default_seed_do_not_interrupt_growth() {
        let mut p = slab();
        let mut a = recipe("selective", 4., 1.);
        a.mat = 7;
        a.mask = 0;
        let mut b = a.clone();
        b.nm = 6.;
        b.params.insert("seedMat".into(), 1.);
        let mut disabled = Step::new("deposit", 6, 9., -1);
        disabled.off = true;
        p.steps.extend([a, disabled, b]);
        let mut e = Engine::default();
        assert_eq!(e.run(&p, 2).unwrap().height(), 54);
        let grown = e.run(&p, 3).unwrap();
        assert_eq!(grown.height(), 60);
        assert_eq!(grown.at(12, 8, 51), 7);
        assert_eq!(Volume::last_change(&p, 3, [40, 8, 57]).unwrap(), 3);
        assert_eq!(Volume::last_change(&p, 3, [40, 8, 52]).unwrap(), 1);
        p.steps[2].off = false;
        assert_eq!(e.run(&p, 3).unwrap().height(), 63);
        p.steps[2].off = true;
        same_section(&grown, &e.run(&p, 3).unwrap());
        p.steps.remove(2);
        same_section(&grown, &run(&p));
    }

    #[test]
    fn explicit_ald_cycles_are_added_before_rounding_to_the_grid() {
        let mut p = trench();
        let mut ald = recipe("ald", 20., 1.);
        ald.params.insert("cycles".into(), 100.);
        p.steps.push(ald.clone());
        let target = run(&p);
        p.steps[2].params.insert("cycles".into(), 37.);
        ald.params.insert("cycles".into(), 63.);
        p.steps.push(ald);
        let mut e = Engine::default();
        e.run(&p, 2).unwrap();
        let preview = image(&p, 3, &mut e, None, false, |_, _| {}).unwrap();
        same_section(&target, &preview.volume);
        assert_eq!(p.steps[3].params["cycles"], 63.);
        let saved: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        same_section(&target, &run(&saved));
    }

    #[test]
    fn split_film_replays_the_same_trench_but_respects_recipe_changes() {
        for op in ["deposit", "ald", "cvd", "pvd"] {
            let mut p = trench();
            p.steps.push(recipe(op, 10., 1.));
            let one = run(&p);
            p.steps[2].nm = 4.;
            p.steps.push(recipe(op, 6., 1.));
            let mut e = Engine::default();
            assert_eq!(e.run(&p, 2).unwrap().height(), 54);
            same_section(&one, &e.run(&p, 3).unwrap());
            p.steps[3].mask = 0;
            assert_eq!(e.run(&p, 3).unwrap().col(0, 8).len(), 54);
            p.steps[3].mask = -1;
            p.steps[2].off = true;
            assert_eq!(e.run(&p, 3).unwrap().height(), 56);
        }
    }
}

// Opt-in release survey. Each operation starts from the same cached input.
// Bound long solves via the same cancellation ticket used by live previews.
#[test]
#[ignore = "manual fine-grid process timings"]
fn fine_grid_survey() {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let limit = std::env::var("NANOFAB_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3000);
    let cases = std::env::var("NANOFAB_CASES").unwrap_or("0.5,0.2,0.1,nand".into());
    let ops = std::env::var("NANOFAB_OPS").unwrap_or_default();
    let mut cancelled = Vec::new();
    for case in cases.split(',') {
        let nand = case.starts_with("nand");
        let p = if nand {
            Project::automatic_example(2)
                .resampled(if case == "nand1" { 0.1 } else { 0.5 })
                .unwrap()
        } else {
            let mut layout = trench();
            let pitch = if let Some(pitch) = case.strip_prefix("via") {
                layout.die.d = 60;
                layout.masks[0].rects.clear();
                layout.masks[0].circles = vec![[39., 27., 16.]];
                pitch
            } else {
                case
            };
            layout.resampled(pitch.parse().unwrap()).unwrap()
        };
        let mut engine = Engine::default();
        let input = engine.run(&p, p.steps.len() - 1).unwrap();
        for &(op, _) in OPS {
            if !ops.is_empty() && !ops.split(',').any(|name| op == name) {
                continue;
            }
            let mut v = if op == "base" {
                Volume::new(&p.die)
            } else {
                (*input).clone()
            };
            let mut s = if std::env::var("NANOFAB_MODE").as_deref() == Ok("original") {
                composer::preset(op, true)
            } else {
                composer::new_step(op, &p)
            };
            let target = if nand { 10 } else { 1 };
            match op {
                "etch" | "hole" | "wet" | "lateral" | "release" | "strip" | "clean" | "anneal"
                | "recess" => {
                    s.mat = target;
                    s.params.remove("timeSec");
                }
                "base" => s = p.steps[0].clone(),
                "multi" => {
                    s.rates.clear();
                    s.rates.insert(target.to_string(), 20.);
                }
                "fill" => s.nm = input.height() as f32 * v.unit,
                "expose" | "develop" | "ash" => {
                    v.apply(&p, &Step::new("resist", 9, 20., -1)).unwrap();
                    if op == "develop" {
                        v.apply(&p, &Step::new("expose", 9, 5., 0)).unwrap();
                    }
                }
                _ => {}
            }
            let mut project = p.clone();
            if op == "base" {
                project.steps.truncate(1);
            } else {
                project.steps.push(s.clone());
            }
            project.validate().unwrap();
            let ticket: crate::runtime::Ticket = Default::default();
            crate::runtime::begin(ticket.clone(), 0);
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let timer = std::thread::spawn(move || {
                if matches!(
                    rx.recv_timeout(Duration::from_millis(limit)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    ticket.store(1, Ordering::Relaxed);
                }
            });
            let start = Instant::now();
            let result = v.apply(&p, &s);
            let ms = start.elapsed().as_secs_f64() * 1000.;
            drop(tx);
            timer.join().unwrap();
            crate::runtime::begin(Default::default(), 0);
            let status = match result {
                Err(e) if e == "공정 계산 취소" => {
                    cancelled.push(format!("{case}/{op}"));
                    e
                }
                Err(e) => panic!("{case}/{op} {e}"),
                Ok(()) => {
                    let hash = |x: &[u8]| {
                        let mut h = DefaultHasher::new();
                        x.hash(&mut h);
                        h.finish()
                    };
                    let keys: Vec<_> = v.stacks.iter().map(|c| hash(c)).collect();
                    let mut h = DefaultHasher::new();
                    for &k in &v.ids {
                        keys[k as usize].hash(&mut h);
                    }
                    format!(
                        "{:016x} h={} {} {:?}",
                        h.finish(),
                        v.height(),
                        v.physics_note,
                        v.seal_nm
                    )
                }
            };
            eprintln!("GRID {case} {op} {ms:.3} {status}");
        }
    }
    assert!(
        cancelled.is_empty(),
        "timed out after {limit} ms: {cancelled:?}"
    );
}
