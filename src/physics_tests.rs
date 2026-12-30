use super::*;
fn physical(op: &str, m: u8, nm: f32, mask: i32) -> Step {
    tuned(op, m, nm, mask, &[("physics", 1.)])
}
#[test]
fn flat_reference_and_subcell_history() {
    for op in [
        "ald", "cvd", "pvd", "metal", "coat", "etch", "wet", "release", "multi",
    ] {
        let mut p = sample();
        let grow = matches!(op, "ald" | "cvd" | "pvd" | "metal" | "coat");
        let mut step = physical(op, if grow { 2 } else { 1 }, 4., -1);
        if op == "multi" {
            step.rates.insert("1".into(), 4.);
        }
        p.steps.push(step);
        for mode in [1., 2.] {
            p.steps[1].params.insert("physics".into(), mode);
            p.validate().unwrap();
            let v = run(&p);
            assert_eq!(v.height(), if grow { 14 } else { 6 }, "{op}");
            assert_eq!(v.stacks.len(), 1);
        }
    }
    let mut p = sample();
    let mut s = physical("ald", 4, 1., -1);
    s.params.insert("cycles".into(), 3.);
    p.steps.extend([s.clone(), s.clone(), s]);
    let mut e = Engine::default();
    p.validate().unwrap();
    assert_eq!(e.run(&p, 1).unwrap().height(), 10);
    assert_eq!(e.run(&p, 2).unwrap().height(), 11);
    assert_eq!(e.run(&p, 3).unwrap().height(), 11);
    assert_eq!(run(&p).height(), 11);
}
#[test]
fn kinetic_rates_stop_and_mask() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 5., -1));
    let mut s = physical("etch", 2, 12., 0);
    s.params.insert("stopMat".into(), 1.);
    p.steps.push(s);
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 10);
    assert_eq!(v.col(0, 0).len(), 15);
    p.steps[2].params.insert("ionFlux".into(), 0.);
    p.steps[2].params.insert("chemical".into(), 0.);
    assert_eq!(run(&p).col(10, 10).len(), 15);
    p.steps[2] = physical("multi", 2, 10., 0);
    p.steps[2].rates.insert("1".into(), 80.);
    p.steps[2].rates.insert("2".into(), 80.);
    p.steps[2].params.insert("stopMat".into(), 1.);
    assert_eq!(run(&p).col(10, 10).len(), 10);
}
#[test]
fn saturation_and_transport() {
    let mut p = sample();
    p.steps[0].nm = 60.;
    p.masks[0].rects = vec![[3, 2, 7, 18], [10, 2, 18, 18]];
    p.steps.push(physical("etch", 1, 46., 0));
    let v = run(&p);
    let depths = [5, 14].map(|x| 60 - v.col(x, 10).len());
    println!("dry depth {depths:?}");
    assert!(depths[0] < depths[1] && depths[0] > 1);
    p.steps[1] = Step::new("etch", 1, 50., 0);
    p.steps.push(physical("ald", 4, 2., -1));
    p.steps[2].params.insert("dose".into(), 1.);
    let a = run(&p);
    p.steps[2].params.insert("dose".into(), 80.);
    let b = run(&p);
    println!("ald stats {} {}", a.stats()[4], b.stats()[4]);
    assert!(b.stats()[4] > a.stats()[4]);
    assert_eq!(b.at(13, 10, 10), 4);
    assert_eq!(a.at(13, 10, 10), 0);
}
#[test]
fn pressure_oxide_and_facet_reference() {
    let mut p = sample();
    p.steps.push(physical("cmp", 1, 5., -1));
    assert_eq!(run(&p).height(), 5);
    p.steps[1].params.insert("stopMat".into(), 1.);
    assert_eq!(run(&p).height(), 10);
    p.steps[1] = physical("oxide", 2, 5., -1);
    p.steps[1].params.insert("timeSec".into(), 262.5);
    assert_eq!(p.steps[1].nominal(), 5.);
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 13);
    assert_eq!(v.stats()[2], 2000);
    let oxide = p.steps[1].clone();
    p.steps.push(oxide);
    assert!(crate::kinetics::oxide_delta(&p.steps[2], 5.) < 5.);
    p.steps.truncate(1);
    let mut seed = Step::new("deposit", 2, 1., 0);
    seed.invert = true;
    p.steps.extend([seed, physical("epi", 3, 6., -1)]);
    let a = run(&p);
    assert_eq!(a.col(10, 10).len(), 16);
    assert!(a.col(4, 10).len() > 11);
    assert_eq!(a.at(4, 10, 10), 2);
}
#[test]
fn physics_open_and_sealed() {
    let mut p = sample();
    p.steps[0].nm = 30.;
    p.masks[0].rects = vec![[7, 2, 13, 18]];
    p.steps.push(Step::new("etch", 1, 25., 0));
    p.steps.push(physical("cvd", 5, 6., -1));
    let a = run(&p);
    let n = crate::compressed::voids(&a).unwrap().0;
    println!("sealed {n} {:?}", a.seal_nm);
    assert!(n > 0 && a.seal_nm.is_some());
    p.steps.push(physical("ald", 4, 2., -1));
    let b = run(&p);
    assert_eq!(crate::compressed::voids(&b).unwrap().0, n);
    assert_eq!(b.at(10, 10, 8), 0);
}
#[test]
fn integrated_physics_examples() {
    for json in [
        include_str!("../examples/Physics-Etch.json"),
        include_str!("../examples/Physics-NAND.json"),
        include_str!("../examples/Physics-DRAM.json"),
    ] {
        let p: Project = serde_json::from_str(json).unwrap();
        p.validate().unwrap();
        let mut e = Engine::default();
        let idx = p.steps.iter().position(|s| s.physics() > 0).unwrap();
        let now = std::time::Instant::now();
        let v = e.run(&p, idx).unwrap();
        let y = v.d / 2;
        let x = if p.name.contains("DRAM") {
            vec![100]
        } else {
            p.masks[0].circles.iter().map(|a| a[0] as usize).collect()
        };
        println!(
            "{} {:?} {:?} {}",
            p.name,
            now.elapsed(),
            x.iter().map(|&x| v.col(x, y).len()).collect::<Vec<_>>(),
            v.physics_note
        );
        if p.name.contains("DRAM") {
            assert_eq!(v.col(100, 48).last(), Some(&8));
        }
        if p.name.contains("NAND") {
            assert!(x.iter().all(|&x| v.col(x, y).last() == Some(&1)));
        }
        let v = e.run(&p, p.steps.len() - 1).unwrap();
        println!(
            "final {} {:?} {:?} {:?}",
            p.name,
            now.elapsed(),
            v.seal_nm,
            v.stats()
        );
        if p.name.contains("DRAM") {
            assert_eq!(crate::metrology::area(&v, [5, 7]).raw, 0.);
        }
        if p.name.contains("NAND") {
            assert!(v.stats()[10] > 0);
        }
    }
}
#[test]
fn custom_reaction_overrides_and_cache() {
    let mut p = with_materials();
    p.steps.push(Step::new("deposit", 20, 10., -1));
    let mut etch = physical("etch", 20, 5., -1);
    etch.params.insert("timeSec".into(), 5.);
    p.steps.push(etch);
    let mut e = Engine::default();
    let a = e.run(&p, 2).unwrap();
    let mut law = crate::kinetics::law(20);
    law.rate = 24.;
    p.materials.0[0].kinetics = Some(law);
    let q: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    q.validate().unwrap();
    assert_eq!(a.height(), 15);
    assert_eq!(e.run(&q, 2).unwrap().height(), 18);
    p.steps[2].params.insert("rateNm".into(), 60.);
    assert_eq!(e.run(&p, 2).unwrap().height(), 15);
    p.materials.0[0].kinetics.as_mut().unwrap().stick = 1.5;
    assert!(p.validate().is_err());
}
#[test]
fn blanket_and_patterned_planes_agree() {
    for op in [
        "ald", "cvd", "pvd", "etch", "wet", "spacer", "metal", "release",
    ] {
        let mut p = sample();
        p.masks[0].rects = vec![[0, 0, 20, 20]];
        let mut s = physical(
            op,
            if matches!(op, "etch" | "wet" | "release") {
                1
            } else {
                6
            },
            4.,
            -1,
        );
        s.params.insert("physics".into(), 2.);
        p.steps.push(s);
        let v = run(&p);
        p.steps[1].mask = 0;
        let w = run(&p);
        assert_eq!(v.stats(), w.stats(), "{op}");
        assert_eq!(v.col(10, 10), w.col(10, 10));
    }
}
#[test]
fn layered_physics_deterministic_and_masked_seed() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 18, 1., 0));
    let mut metal = physical("metal", 8, 3., -1);
    metal.params.insert("seedMat".into(), 18.);
    p.steps.push(metal);
    let v = run(&p);
    assert_eq!(v.at(1, 1, 10), 0);
    assert_eq!(v.at(10, 10, 11), 8);
    let mut q = sample();
    q.steps.push(physical("etch", 1, 6., 0));
    let simulate = |n| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
            .install(|| run(&q))
    };
    let a = simulate(1);
    let b = simulate(4);
    assert_eq!(a.ids, b.ids);
    assert_eq!(a.stacks, b.stacks);
    q.steps[1].params.insert("physics".into(), 3.);
    assert!(q.validate().is_err());
}
#[test]
fn exposure_carry_survives_checkpoint_and_mask() {
    let mut p = sample();
    let mut s = physical("ald", 4, 1., -1);
    s.params.insert("cycles".into(), 3.);
    p.steps.push(s.clone());
    s.mask = 0;
    p.steps.push(s);
    let mut e = Engine::default();
    let v = e.run(&p, 2).unwrap();
    assert_eq!(v.at(10, 10, 10), 4);
    assert_eq!(v.at(1, 1, 10), 0);
    p.steps[2].params.insert("dose".into(), 0.);
    assert_eq!(e.run(&p, 2).unwrap().stats()[4], 0);
}
#[test]
fn precision_hole_and_real_spacer() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 6., 0));
    let mut sp = physical("spacer", 6, 2., -1);
    sp.params.insert("physics".into(), 2.);
    p.steps.push(sp);
    let v = run(&p);
    assert_eq!(v.at(4, 10, 13), 6);
    assert_eq!(v.col(10, 10).len(), 16);
    assert_eq!(v.col(0, 0).len(), 10);
    p.steps[2] = physical("hole", 2, 5., -1);
    assert!(run(&p).col(10, 10).len() < 16);
}
#[test]
fn thermal_flow_preserves_material_after_shrink() {
    let mut p = sample();
    p.steps.extend([
        Step::new("deposit", 2, 4., -1),
        Step::new("deposit", 2, 6., 0),
    ]);
    let v = run(&p);
    p.steps
        .push(tuned("anneal", 2, 1., -1, &[("flowPasses", 10.)]));
    let b = run(&p);
    assert_eq!(b.stats(), v.stats());
    assert!(b.height() < v.height());
    p.steps[3].params.insert("shrinkPct".into(), 50.);
    assert_eq!(run(&p).stats()[2], v.stats()[2] / 2);
}
#[test]
fn exposure_rounding_and_nucleation_delay() {
    let mut p = sample();
    p.steps.extend([
        Step::new("resist", 9, 3., -1),
        Step::new("expose", 9, 1., 0),
    ]);
    assert_eq!(run(&p).stats()[14], 300);
    p.steps[2].params.insert("blurNm".into(), 2.);
    let n = run(&p).stats()[14];
    assert!(n > 0 && n < 300);
    p.steps.truncate(1);
    p.steps
        .push(tuned("selective", 2, 6., -1, &[("seedDelayNm", 2.)]));
    assert_eq!(run(&p).height(), 14);
}

#[test]
fn stair_contacts_land_on_distinct_word_lines() {
    let p: Project = serde_json::from_str(include_str!("../examples/NAND-Stairs.json")).unwrap();
    let mut engine = Engine::default();
    let v = engine.run(&p, 7).unwrap();
    assert_eq!(v.stats()[6], 0);
    let contacts = engine.run(&p, 14).unwrap();
    for i in 0..6 {
        let col = contacts.col(34 + i * 20, 24);
        assert_eq!(col.last(), Some(&7));
        assert_eq!(col.len(), 60 - i * 8);
    }
    let v = engine.run(&p, 15).unwrap();
    for i in 0..5 {
        let x = 34 + i * 20;
        assert!(!crate::inspect::connected(&v, [x, 24, 71], [x + 20, 24, 71]).unwrap());
        assert!(crate::inspect::connected(&v, [x, 24, 71], [x, 24, 59 - 8 * i]).unwrap());
    }
}
#[test]
fn polish_pressure_tracks_exposed_density() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 10., 0));
    let mut s = Step::new("deposit", 6, 10., 0);
    s.invert = true;
    p.steps.push(s);
    p.steps.push(tuned(
        "cmp",
        2,
        5.,
        -1,
        &[
            ("physics", 1.),
            ("windowNm", 1.),
            ("compliance", 500.),
            ("stopMat", 6.),
        ],
    ));
    let a = run(&p);
    p.steps[3].params.insert("densityPct".into(), 100.);
    let b = run(&p);
    assert!(b.col(10, 10).len() < a.col(10, 10).len());
    assert_eq!(b.col(1, 1).len(), 20);
}

#[test]
fn loading_and_deep_supply_change_material_balance() {
    let mut p = sample();
    p.steps[0].nm = 30.;
    p.steps.push(physical("etch", 1, 15., 0));
    let default = run(&p);
    p.steps[1]
        .params
        .extend([("loadingPct".into(), 90.), ("loadingNm".into(), 3.)]);
    assert!(run(&p).col(10, 10).len() > default.col(10, 10).len());
    p.steps[1] = Step::new("etch", 1, 24., 0);
    for op in ["ald", "cvd"] {
        p.steps.truncate(2);
        p.steps.push(physical(op, 4, 3., -1));
        let regular = run(&p);
        p.steps[2].params.insert("depthLoss".into(), 2.);
        let starved = run(&p);
        assert!(starved.stats()[4] < regular.stats()[4], "{op}");
    }
}
#[test]
fn pressure_stop_and_wet_boundary_response() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 8., 0));
    let mut w = physical("wet", 2, 2., -1);
    p.steps.push(w.clone());
    let normal = run(&p);
    w.params.insert("interfaceBoost".into(), 2.);
    p.steps[2] = w;
    let fast = run(&p);
    assert!(fast.stats()[2] < normal.stats()[2]);
    p.steps[2] = physical("cmp", 2, 12., -1);
    p.steps[2].params.extend([
        ("padDish".into(), 1.),
        ("padErosion".into(), 1.),
        ("stopMat".into(), 1.),
    ]);
    assert_eq!(run(&p).stats()[1], 4000);
    p.steps[2] = physical("spacer", 6, 3., -1);
    let a = run(&p);
    p.steps[2]
        .params
        .extend([("footShield".into(), 1.), ("rimClear".into(), 0.5)]);
    let b = run(&p);
    assert_ne!(a.stats()[6], b.stats()[6]);
}
#[test]
fn fractional_front_and_shape_response() {
    let mut p = sample();
    let mut s = physical("ald", 4, 1., -1);
    s.params.insert("cycles".into(), 3.);
    p.steps.push(s);
    let v = run(&p);
    let h = v.front_nm(10, 10);
    assert!(h > 10. && h < 10.5, "{h}");
    p.steps[0].nm = 30.;
    p.steps[1] = Step::new("etch", 1, 20., 0);
    p.steps.push(physical("cvd", 4, 3., -1));
    let baseline = run(&p).stats()[4];
    p.steps[2].params.insert("wallRatio".into(), 0.1);
    assert!(run(&p).stats()[4] < baseline);
    p.steps.truncate(2);
    p.steps[1] = physical("etch", 1, 15., 0);
    let baseline = run(&p).stats()[1];
    p.steps[1].params.insert("sideBow".into(), 1.);
    assert!(run(&p).stats()[1] < baseline);
}

#[test]
fn selective_thickness_rounds_once_after_delay_and_selectivity() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 6, 4., 0));
    p.steps.push(tuned(
        "selective",
        7,
        4.,
        -1,
        &[
            ("seedMat", 6.),
            ("seedDelayNm", 1.25),
            ("otherDelayNm", 1.),
            ("leakPct", 20.),
            ("lateralPct", 100.),
        ],
    ));
    p.validate().unwrap();
    let v = run(&p);
    // At 1 nm pitch the nearest layers to 2.75 and 0.6 nm are 3 and 1.
    assert_eq!(&v.col(10, 10)[14..], &[7, 7, 7]);
    assert_eq!(&v.col(0, 0)[10..], &[7]);
    assert_eq!(v.at(2, 10, 12), 7);
    assert_eq!(v.at(1, 10, 12), 0);
}

#[test]
fn oxide_sidewall_uses_the_pitch_normal_to_the_face() {
    let mut p = sample();
    p.die.w = 64;
    p.die.unit = 0.5;
    p.die.pitch = Some([0.5, 0.5, 5.]);
    p.version = p.die.format_version();
    p.masks[0].rects = vec![[20, 0, 44, 20]];
    p.steps.push(Step::new("deposit", 1, 40., 0));
    p.steps
        .push(tuned("oxide", 2, 5., -1, &[("consumePct", 40.)]));
    for (lateral, left, interface) in [(100., 14, 24), (50., 17, 22)] {
        p.steps[2].params.insert("lateralPct".into(), lateral);
        p.validate().unwrap();
        let v = run(&p);
        // On the vertical face, 5 nm oxide consumes 2 nm of Si at full rate.
        for x in 0..32 {
            let expected = if x < left {
                0
            } else if x < interface {
                2
            } else {
                1
            };
            assert_eq!(v.at(x, 10, 5), expected, "{lateral}% at x={x}");
            assert_eq!(v.at(63 - x, 10, 5), expected);
        }
        assert_eq!(v.col(32, 10).len(), 11);
        assert_eq!(v.at(32, 10, 9), 1);
        assert_eq!(v.at(32, 10, 10), 2);
    }
}

#[test]
fn cvd_keeps_the_film_continuous_above_a_sealed_trench() {
    let mut p = sample();
    p.die.w = 48;
    p.die.d = 4;
    p.die.unit = 0.5;
    p.steps.push(Step::new("deposit", 4, 16., 0));
    p.steps.push(physical("cvd", 2, 16., -1));
    for width in [7, 8, 9, 10] {
        p.masks[0].rects = vec![[0, 0, 20, 4], [20 + width, 0, 48, 4]];
        for mode in [1., 2.] {
            p.steps[2].params.insert("physics".into(), mode);
            p.validate().unwrap();
            let v = run(&p);
            assert!(v.seal_nm.is_some());
            assert_eq!(v.at(20 + width / 2, 2, 24), 0);
            assert_eq!(v.col(0, 2).len(), 84);
            for x in 20..20 + width {
                let col = v.col(x, 2);
                let mirror = v.col(39 + width - x, 2);
                assert!(col.len().abs_diff(mirror.len()) <= 1);
                // A buried void can extend above the original rim. Once
                // bridged, the cap must be continuous up to the free surface.
                let first = col[52..].iter().position(|&m| m == 2).unwrap() + 52;
                assert!(
                    col[first..].iter().all(|&m| m == 2),
                    "mode {mode}, w={width}, x={x}, {col:?}"
                );
                assert!(col.len() >= 84 - width.div_ceil(2));
            }
        }
    }
}

#[test]
fn large_field_cvd_keeps_pitch_and_reacts_on_both_sides() {
    // The previous 514 x 514 x 103 scratch grid exceeded 1.25 GB.
    let mut p = sample();
    p.die.w = 512;
    p.die.d = 512;
    p.die.unit = 0.5;
    p.masks[0].rects = vec![[0, 0, 252, 512], [260, 0, 512, 512]];
    p.steps.push(Step::new("deposit", 4, 16., 0));
    let mut cvd = physical("cvd", 2, 16., -1);
    cvd.params.insert("timeSec".into(), 16.);
    p.steps.push(cvd);
    for mode in [1., 2.] {
        p.steps[2].params.insert("physics".into(), mode);
        let v = run(&p);
        let mut reference = p.clone();
        reference.die.d = 4;
        reference.masks[0].rects = vec![[0, 0, 252, 4], [260, 0, 512, 4]];
        let small = run(&reference);
        assert!((v.seal_nm.unwrap() - small.seal_nm.unwrap()).abs() < 0.01);
        assert_eq!((v.w, v.d, v.pitch), (512, 512, [0.5; 3]));
        for y in [0, 255, 256, 511] {
            for x in [0, 511] {
                assert_eq!(v.col(x, y).len(), 84);
                assert_eq!(v.at(x, y, 51), 4);
                assert_eq!(v.at(x, y, 52), 2);
            }
            assert_eq!(v.at(255, y, 24), 0);
            assert_eq!(v.col(255, y).last(), Some(&2));
            for x in 0..512 {
                // The finite relaxation in precision mode includes transverse
                // neighbours in the 4-row reference, unlike the folded solve.
                let a = v.col(x, y);
                let b = small.col(x, 0);
                let delta =
                    a.len().abs_diff(b.len()) + a.iter().zip(b).filter(|(l, r)| l != r).count();
                assert!(
                    delta <= usize::from(mode == 2.),
                    "mode {mode}, x {x}, changed {delta}"
                );
            }
        }
        assert!(v.seal_nm.is_some());
    }
}

#[test]
fn large_field_masked_growth_keeps_fractional_front() {
    let mut p = sample();
    p.die.w = 600;
    p.die.d = 600;
    p.die.unit = 0.5;
    p.masks[0].rects = vec![[0, 0, 300, 301], [300, 299, 600, 600]];
    let mut step = physical("cvd", 2, 16., 0);
    step.params.insert("timeSec".into(), 16.125);
    p.steps.push(step);
    let v = run(&p);
    for (x, y) in [(0, 0), (299, 300), (300, 299), (599, 599)] {
        assert_eq!(v.at(x, y, 51), 2);
        assert!((v.front_nm(x, y) - 26.125).abs() < 1e-4);
    }
    assert_eq!(v.col(0, 599), &[1; 20]);
    assert_eq!(v.col(599, 0), &[1; 20]);
}

#[test]
fn large_field_epi_grows_only_from_exposed_seed() {
    let mut p = sample();
    p.die.w = 512;
    p.die.d = 512;
    p.steps.push(Step::new("deposit", 2, 1., 0));
    p.steps.push(physical("epi", 3, 20., -1));
    let v = run(&p);
    assert_eq!(v.col(511, 511).len(), 30);
    assert_eq!(v.at(10, 10, 10), 2);
    assert!(v.col(10, 10).len() > 11 && v.col(10, 10).len() < 30);
}

#[test]
fn large_field_long_exposure_reaches_the_stop_layer() {
    let mut p = sample();
    p.die.unit = 0.1;
    p.die.max_z = 5000.;
    p.steps.push(Step::new("deposit", 2, 2400., -1));
    let mut s = physical("etch", 2, 2600., -1);
    s.params.insert("stopMat".into(), 1.);
    p.steps.push(s);
    let v = run(&p);
    assert_eq!(v.col(0, 0), &[1; 100]);
}

#[test]
fn large_field_precision_oxide_and_cmp_follow_the_recipe() {
    let mut p = sample();
    p.die.w = 1024;
    p.die.d = 1024;
    p.die.unit = 0.1;
    p.steps[0].nm = 40.;
    let mut oxide = physical("oxide", 2, 10., -1);
    oxide.params.insert("timeSec".into(), 550.);
    p.steps.push(oxide);
    let mut cmp = physical("cmp", 2, 16., -1);
    cmp.params.insert("stopMat".into(), 1.);
    cmp.params.insert("physics".into(), 2.);
    p.steps.push(cmp);
    let mut engine = Engine::default();
    assert_eq!(engine.run(&p, 1).unwrap().col(0, 0).len(), 456);
    let result = engine.run(&p, 2).unwrap();
    assert_eq!(result.height(), 356);
    assert_eq!(result.stats()[2], 0);
}
