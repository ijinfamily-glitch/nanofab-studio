use crate::{
    engine::{Engine, Volume},
    model::*,
    render::*,
};
use std::sync::Arc;
fn run(p: &Project) -> Arc<Volume> {
    Engine::default().run(p, p.steps.len() - 1).unwrap()
}
fn sample() -> Project {
    let mut p = example(4);
    p.die = Die {
        w: 20,
        d: 20,
        unit: 1.,
        ..Default::default()
    };
    p.steps[0].nm = 10.;
    p.masks = vec![Mask {
        name: "M".into(),
        rects: vec![[5, 5, 15, 15]],
        ..Default::default()
    }];
    p
}
#[test]
fn examples_roundtrip() {
    for i in 0..EXAMPLES.len() {
        let a = example(i);
        let b: Project = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(a, b);
        let x = run(&a);
        let y = run(&b);
        assert_eq!(x.stats(), y.stats());
        assert_eq!(x.ids, y.ids);
        assert_eq!(x.stacks, y.stacks)
    }
}
#[test]
fn legacy_defaults_and_unsupported_options() {
    let src = r#"{"version":1,"name":"old","masks":[],"steps":[{"name":"Si","mask":-1,"op":"base","mat":1,"nm":100}]}"#;
    let mut p: Project = serde_json::from_str(src).unwrap();
    assert_eq!(run(&p).height(), 20);
    p.steps[0].params.insert("bow".into(), 1.);
    assert!(p.validate().is_err());
    p.steps[0].params.clear();
    p.steps[0].op = "mystery".into();
    assert!(p.validate().is_err());
}
#[test]
fn cache_invalidates_mask_and_step() {
    let mut engine = Engine::default();
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 5., 0));
    let v = engine.run(&p, 1).unwrap();
    assert_eq!(v.col(5, 5).len(), 15);
    assert!(Arc::ptr_eq(&v, &engine.run(&p, 1).unwrap()));
    p.masks[0].rects[0][0] = 6;
    assert_eq!(engine.run(&p, 1).unwrap().col(5, 5).len(), 10);
    p.steps[0].nm = 20.;
    assert_eq!(engine.run(&p, 1).unwrap().col(6, 5).len(), 25);
    p.steps[1].off = true;
    assert_eq!(engine.run(&p, 1).unwrap().height(), 20);
}
#[test]
fn contact_cd_and_underlayer() {
    let mut p = example(3);
    let v = run(&p);
    assert_eq!(v.col(20, 78).len(), 26);
    assert_eq!(v.col(0, 0).len(), 72);
    assert_eq!((0..40).filter(|&x| v.at(x, 78, 26) == 0).count(), 26);
    p.steps[5].nm = 165.;
    p.steps[5].params.insert("selectivity".into(), 2.);
    assert_eq!(run(&p).col(20, 78).len(), 16);
    p.steps[2].nm = 5.;
    assert!(run(&p).col(0, 0).len() < 72);
}
#[test]
fn negative_and_overlay() {
    let mut p = sample();
    p.steps.push(Step::new("resist", 9, 5., -1));
    let mut e = Step::new("expose", 9, 1., 0);
    e.params.insert("dx".into(), 2.);
    p.steps.push(e);
    let mut d = Step::new("develop", 9, 1., -1);
    d.negative = true;
    p.steps.push(d);
    let v = run(&p);
    assert_eq!(v.at(6, 7, 11), 0);
    assert_eq!(v.at(7, 7, 11), 9)
}
#[test]
fn mask_taper() {
    let mut p = sample();
    let mut e = Step::new("etch", 1, 9., 0);
    e.params.insert("angle".into(), 45.);
    p.steps.push(e);
    let v = run(&p);
    assert_eq!(v.col(0, 0).len(), 10);
    assert_eq!(v.col(5, 5).len(), 9);
    assert_eq!(v.col(10, 10).len(), 5)
}
#[test]
fn isolation_and_spacer() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 8., 0));
    p.steps.push(Step::new("spacer", 6, 2., -1));
    let v = run(&p);
    assert_eq!(v.col(9, 9).len(), 18);
    assert_eq!(v.col(1, 1).len(), 10);
    assert_eq!(v.at(4, 8, 13), 6);
}
#[test]
fn buried_void_stays_closed() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 10., -1));
    p.steps.push(Step::new("deposit", 6, 5., -1));
    p.steps.push(Step::new("etch", 6, 5., 0));
    p.steps.push(Step::new("release", 2, 14., -1));
    let v = run(&p);
    assert_eq!(v.at(4, 10, 19), 0);
    assert_eq!(v.at(4, 10, 20), 6);
    p.steps.push(Step::new("fill", 7, 25., 0));
    p.steps.push(Step::new("ald", 8, 2., -1));
    let v = run(&p);
    assert_eq!(v.at(4, 10, 19), 0);
    assert_eq!(v.at(4, 10, 25), 8);
    assert!(crate::compressed::voids(&v).unwrap().0 > 0);
}
#[test]
fn multi_stop_and_cmp() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 7, 8., -1));
    p.steps.push(Step::new("deposit", 2, 6., -1));
    let mut m = Step::new("multi", 7, 1., 0);
    m.rates.insert("7".into(), 8.);
    m.rates.insert("2".into(), 12.);
    p.steps.push(m);
    assert_eq!(run(&p).col(7, 8).len(), 14);
    p.steps.push(Step::new("cmp", 7, 12., -1));
    assert_eq!(run(&p).height(), 12);
}
#[test]
fn substrate_conversion_and_flip() {
    let mut p = sample();
    p.steps.push(Step::new("oxide", 2, 5., 0));
    let v = run(&p);
    assert_eq!(v.height(), 13);
    assert_eq!(v.at(7, 6, 8), 2);
    p.steps.push(Step::new("silicide", 15, 3., -1));
    let v = run(&p);
    assert_eq!(v.at(0, 0, 8), 15);
    p.steps.push(Step::new("flip", 1, 1., -1));
    p.steps.push(Step::new("flip", 1, 1., -1));
    assert_eq!(v.stats(), run(&p).stats());
}
#[test]
fn dimensions_and_caps() {
    let mut p = sample();
    p.die.max_z = 9.;
    assert!(Engine::default().run(&p, 0).is_err());
    p.die.w = usize::MAX;
    assert!(p.validate().is_err());
    p = sample();
    p.steps[0].mask = 99;
    assert!(p.validate().is_err());
}
#[test]
fn all_planes_and_picking() {
    let v = run(&example(0));
    for axis in 0..3 {
        for hidden in [0, 1 << 2 | 1 << 6] {
            let mut s = Slice {
                axis,
                cut: true,
                hidden,
                pos: 0,
            };
            s.pos = s.dims(&v)[axis] / 2;
            let (nx, ny) = s.size(&v);
            for x in 0..nx {
                for y in 0..ny {
                    let [i, j, k] = s.xyz(x, y);
                    assert_eq!(s.sample(&v, x, y), s.visible(v.at(i, j, k)))
                }
            }
            let mesh = Mesh::build(&v, s).unwrap();
            for (az, el) in [
                (0., 0.),
                (0.7, 0.4),
                (-1.4, -0.8),
                (0., std::f32::consts::FRAC_PI_2),
            ] {
                let (_, f) = render(
                    &v,
                    &mesh,
                    Camera {
                        az,
                        el,
                        ..Default::default()
                    },
                    240,
                    180,
                    true,
                );
                let (mut good, mut bad) = (0, 0);
                for i in 0..240 {
                    for j in 0..180 {
                        if let Some((a, m)) =
                            f.pick((i as f32 + 0.5) / 240., (j as f32 + 0.5) / 180.)
                        {
                            let [x, y, z] = a.map(|v| v.floor() as usize);
                            if x < v.w && y < v.d && s.visible(v.at(x, y, z)) == m {
                                good += 1
                            } else {
                                bad += 1
                            }
                        }
                    }
                }
                assert!(
                    good > 500 && bad * 1000 < good,
                    "axis {axis} az {az} el {el} good {good}, bad {bad}"
                );
            }
        }
    }
}
#[test]
fn flat_gds() {
    let mut data = vec![];
    let mut record = |tag: u8, b: &[u8]| {
        data.extend_from_slice(&((b.len() + 4) as u16).to_be_bytes());
        data.extend([tag, 0]);
        data.extend_from_slice(b)
    };
    let mut units = [0; 16];
    units[8] = 57;
    units[9] = 16;
    record(3, &units);
    record(5, &[]);
    record(8, &[]);
    record(13, &[0, 7]);
    record(14, &[0, 2]);
    let pts: Vec<u8> = [-4i32, 2, 12, 2, 12, 18, -4, 18, -4, 2]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    record(16, &pts);
    record(17, &[]);
    record(7, &[]);
    record(4, &[]);
    let (_, m, _) = crate::gds::decode(&data, &sample().die).unwrap();
    assert_eq!(m[0].name, "GDS 7/2");
    assert_eq!(m[0].rects, vec![[0, 0, 4, 4]]);
    let mut p = sample();
    p.set_auto(true);
    let (expanded, added, _) = crate::gds::decode(&data, &p.die).unwrap();
    assert_eq!(expanded.origin, [-10, 0]);
    assert_eq!(expanded.w, p.die.w + 1);
    assert_eq!(added[0].rects, vec![[0, 0, 4, 4]]);
    let (again, same, _) = crate::gds::decode(&data, &expanded).unwrap();
    assert_eq!(again.origin, expanded.origin);
    assert_eq!(same, added);
    data.pop();
    assert!(crate::gds::decode(&data, &sample().die).is_err())
}
#[test]
fn all_operations_execute() {
    for &(op, _) in OPS.iter().skip(1) {
        let mut p = sample();
        let mut s = Step::new(op, 2, 2., if has_mask(op) { 0 } else { -1 });
        if op == "multi" {
            s.rates.insert("1".into(), 2.);
        }
        p.steps.push(s);
        let v = run(&p);
        if op == "stack" {
            assert_eq!(v.height(), 34);
        } else {
            assert!(v.height() <= 12, "{op}");
        }
    }
}

#[test]
fn etch_time_boundary_and_growth() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 300., -1));
    let mut m = Step::new("multi", 2, 300., -1);
    m.rates.insert("2".into(), 300.);
    p.steps.push(m);
    p.steps.push(Step::new("selective", 19, 10., -1));
    for (t, oxide, grown) in [(59.8, 1, 0), (60., 0, 10), (60.2, 0, 10)] {
        p.steps[2].params.insert("seconds".into(), t);
        let v = run(&p);
        assert_eq!(v.stats()[2], 400 * oxide);
        assert_eq!(v.stats()[19], 400 * grown);
    }
}
#[test]
fn cmp_only_dishes_target() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 8, 5., 0));
    p.steps.push(Step::new("fill", 2, 15., -1));
    let mut cmp = Step::new("cmp", 8, 15., -1);
    cmp.params.insert("dish".into(), 2.);
    p.steps.push(cmp);
    let v = run(&p);
    assert_eq!(v.col(6, 7).len(), 13);
    assert_eq!(v.col(0, 0).len(), 15)
}
#[test]
fn dense_and_compressed_sidewalls() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 8., -1));
    p.steps.push(Step::new("deposit", 6, 4., -1));
    p.steps.push(Step::new("etch", 6, 4., 0));
    for op in ["release", "wet", "lateral", "ald"] {
        let m = if op == "ald" { 8 } else { 2 };
        let s = Step::new(op, m, 4., -1);
        let mut a = (*run(&p)).clone();
        crate::compressed::apply(&mut a, &s, 4, &[], 900).unwrap();
        let mut q = p.clone();
        q.steps.push(s);
        let b = run(&q);
        for y in 0..20 {
            for x in 0..20 {
                assert_eq!(a.col(x, y), b.col(x, y), "{op} {x} {y}");
            }
        }
    }
}
#[test]
fn nand256_visibility_and_followup() {
    let p = example(5);
    let mut e = Engine::default();
    let last = p.steps.len() - 1;
    let v = e.run(&p, last).unwrap();
    for hidden in [1 << 2, 1 << 7, !(1 << 7)] {
        let s = Slice {
            axis: 1,
            pos: 896,
            cut: true,
            hidden,
        };
        let mesh = Mesh::build(&v, s).unwrap();
        let now = std::time::Instant::now();
        let (_, f) = render(&v, &mesh, Camera::default(), 900, 450, true);
        let mut hits = 0;
        for y in 0..450 {
            for x in 0..900 {
                if let Some((_, m)) = f.pick((x as f32 + 0.5) / 900., (y as f32 + 0.5) / 450.) {
                    assert_ne!(s.visible(m), 0);
                    hits += 1
                }
            }
        }
        println!("hidden {hidden} hits {hits} {:?}", now.elapsed());
        assert!(hits > 10000)
    }
    for op in ["wet", "strip", "release", "lateral"] {
        let mut q = p.clone();
        q.steps.push(Step::new(op, 2, 3., -1));
        let t = std::time::Instant::now();
        let b = e.run(&q, last + 1).unwrap();
        println!("{op} {:?} {} stacks", t.elapsed(), b.stacks.len());
        assert_eq!(b.at(192, 128, 100), 0);
        assert_eq!(b.at(192, 128, 110), 7);
        if op == "strip" {
            assert_eq!(b.stats()[2], 0)
        } else {
            assert_eq!(b.at(196, 128, 100), 2)
        }
    }
}

#[test]
fn grid_keeps_dimensions() {
    let p = example(3);
    let q = p.resampled(0.5).unwrap();
    assert_eq!(q.die.w, 1000);
    assert_eq!(q.die.d, 780);
    assert_eq!(q.masks[0].circles[0][2], 65.);
    assert_eq!(q.resampled(2.5).unwrap(), p);
    let roi = p.region([20, 15, 35, 40], 0.5).unwrap();
    let v = run(&roi);
    assert_eq!(v.col(0, 75).len(), 130);
    assert_eq!(v.col(90, 75).len(), 360);
    assert!(sample().resampled(2.5).is_ok());
    let mut bad = sample();
    bad.masks[0].rects[0][0] = 6;
    assert!(bad.resampled(2.5).is_err());
}
#[test]
fn measurement_and_air() {
    let v = run(&example(3));
    let mut plane = crate::inspect::Plane {
        s: Slice {
            axis: 1,
            pos: 78,
            cut: true,
            hidden: 1 << 2,
        },
        ab: None,
    };
    assert_eq!(plane.span(&v, 20, 26), (0, 65., 115.));
    assert_eq!(plane.raw(&v, 0, 26), 2);
    assert_eq!(plane.s.sample(&v, 0, 26), 0);
    let hole = crate::inspect::opening(&v, 20, 78).unwrap();
    assert_eq!(hole.cd, [65.; 3]);
    assert_eq!(hole.angle, 90.);
    plane.ab = Some([0, 0, 120, 90]);
    assert_eq!(plane.size(&v).0, 150);
    assert_eq!(plane.xyz(149, 0), [119, 89, 0]);
}
#[test]
fn metal_path() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 8, 5., -1));
    let a = [1, 10, 11];
    let b = [18, 10, 11];
    assert_eq!(crate::inspect::connected(&run(&p), a, b), Ok(true));
    p.masks[0].rects[0] = [5, 0, 15, 20];
    p.steps.push(Step::new("etch", 8, 5., 0));
    assert_eq!(crate::inspect::connected(&run(&p), a, b), Ok(false));
}

#[test]
fn incremental_matches_replay() {
    let mut p = sample();
    let mut engine = Engine::default();
    p.steps.push(Step::new("deposit", 2, 5., 0));
    p.steps.push(Step::new("etch", 2, 1., -1));
    p.steps.push(Step::new("deposit", 7, 3., -1));
    for i in 0..6 {
        match i {
            1 => p.masks[0].rects[0][0] += 2,
            2 => p.steps[1].nm = 7.,
            3 => p.steps[1].off = true,
            4 => p.steps[1].off = false,
            5 => p.steps[2] = Step::new("wet", 2, 2., -1),
            _ => {}
        }
        let v = engine.run(&p, 3).unwrap();
        let fresh = run(&p);
        assert_eq!(v.height(), fresh.height());
        for y in 0..v.d {
            for x in 0..v.w {
                assert_eq!(v.col(x, y), fresh.col(x, y), "edit {i}, x={x}, y={y}");
            }
        }
    }
}

#[test]
fn v1_expanded_nand_matches_repeated_pair() {
    let mut p = example(5);
    // Use the same film count and etch with a smaller XY map for a full replay.
    p.die.w = 64;
    p.die.d = 64;
    p.masks[0].circles = vec![[32., 32., 12.]];
    let paired = run(&p);
    let old_steps = (0..256).flat_map(|_| {
        [
            Step::new("deposit", 2, 10., -1),
            Step::new("deposit", 7, 10., -1),
        ]
    });
    p.steps.splice(1..2, old_steps);
    let legacy: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    let expanded = run(&legacy);
    assert_eq!(expanded.height(), 5220);
    assert_eq!(expanded.col(32, 32).len(), 100);
    for i in 0..64 * 64 {
        assert_eq!(expanded.col(i % 64, i / 64), paired.col(i % 64, i / 64));
    }
}

#[test]
fn transparent_top_view_keeps_first_surface_pick() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 5., 0));
    let v = run(&p);
    let s = Slice {
        axis: 1,
        pos: 10,
        cut: false,
        hidden: 0,
    };
    let camera = Camera {
        az: 0.,
        el: std::f32::consts::FRAC_PI_2,
        ..Camera::default()
    };
    let mut opacity = [100; MATERIAL_CAP];
    opacity[2] = 40;
    let transparent = Mesh::with_opacity(&v, s, opacity).unwrap();
    let (image, f) = render(&v, &transparent, camera, 320, 240, false);
    assert_eq!(f.pick(0.5, 0.5).unwrap().1, 2);
    let (opaque, _) = render(&v, &Mesh::build(&v, s).unwrap(), camera, 320, 240, false);
    assert_ne!(
        image.pixels[120 * 320 + 160],
        opaque.pixels[120 * 320 + 160]
    );
    let hidden = Mesh::with_opacity(
        &v,
        Slice {
            hidden: 1 << 2,
            ..s
        },
        opacity,
    )
    .unwrap();
    let (_, f) = render(&v, &hidden, camera, 320, 240, false);
    assert_eq!(f.pick(0.5, 0.5).unwrap().1, 1);
}

#[test]
fn polygon_wire_mask_roundtrip_and_crop() {
    use crate::outline::Outline;
    let mut p = sample();
    p.masks[0].rects.clear();
    p.masks[0].paths = vec![
        Outline {
            points: vec![[2., 2.], [10., 2.], [10., 5.], [5., 5.], [5., 9.], [2., 9.]],
            width: 0.,
        },
        Outline {
            points: vec![[12., 12.], [17., 12.], [17., 17.]],
            width: 2.,
        },
    ];
    p.steps.push(Step::new("deposit", 8, 2., 0));
    let v = run(&p);
    for (x, y, expected) in [
        (3, 8, 8),
        (9, 4, 8),
        (6, 6, 0),
        (11, 12, 8),
        (14, 11, 8),
        (15, 10, 0),
        (17, 16, 8),
        (17, 17, 8),
        (16, 18, 0),
    ] {
        assert_eq!(v.at(x, y, 11), expected, "{x} {y}");
    }
    let saved = serde_json::to_vec(&p).unwrap();
    let loaded: Project = serde_json::from_slice(&saved).unwrap();
    assert_eq!(loaded, p);
    let fine = loaded.resampled(0.5).unwrap();
    assert_eq!(fine.masks[0].paths[1].width, 4.);
    assert_eq!(fine.resampled(1.).unwrap(), p);
    let roi = run(&p.region([4, 4, 12, 11], 1.).unwrap());
    for x in 0..12 {
        for y in 0..11 {
            assert_eq!(v.col(x + 4, y + 4), roi.col(x, y));
        }
    }
    p.steps[1].params.insert("bias".into(), -2.);
    assert_eq!(run(&p).at(14, 12, 11), 0);
    p.steps[1].params.insert("bias".into(), 2.);
    assert_eq!(run(&p).at(14, 10, 11), 8);
    p.steps[1].params.insert("dx".into(), 2.);
    assert_eq!(run(&p).at(2, 3, 11), 0);
    p.steps[1].invert = true;
    assert_eq!(run(&p).at(2, 3, 11), 8);
}
#[test]
fn old_masks_and_invalid_paths() {
    let mut p = sample();
    assert!(!serde_json::to_string(&p).unwrap().contains("drawPaths"));
    let m: Mask = serde_json::from_str(r#"{"name":"old","rects":[[0,0,8,4]]}"#).unwrap();
    assert!(m.paths.is_empty());
    p.masks[0].paths.push(crate::outline::Outline {
        points: vec![[1., 2.], [4., 5.]],
        width: 0.,
    });
    assert!(p.validate().is_err());
    p.masks[0].paths[0].width = 3.;
    assert!(p.validate().is_ok());
    p.masks[0].paths[0].points.push([22., 8.]);
    assert!(p.validate().is_err());
}

#[test]
fn bundled_mask_example_has_ten_separate_copper_traces() {
    let p: Project = serde_json::from_str(include_str!("../examples/Cu-Array.json")).unwrap();
    let v = run(&p);
    assert_eq!(v.height(), 52);
    assert_eq!(p.masks[0].circles.len(), 10);
    assert_eq!(p.masks[0].paths.len(), 20);
    for row in 0..2 {
        for col in 0..5 {
            let (x, y) = (39 * col, 78 * row);
            let start = [15 + x, 18 + y, 48];
            let end = [31 + x, 60 + y, 48];
            assert_eq!(v.at(start[0], start[1], 48), 8);
            assert_eq!(crate::inspect::connected(&v, start, end), Ok(true));
            if col > 0 {
                assert_eq!(
                    crate::inspect::connected(&v, start, [15 + x - 39, 18 + y, 48]),
                    Ok(false)
                );
            }
            if row > 0 {
                assert_eq!(
                    crate::inspect::connected(&v, start, [15 + x, 18, 48]),
                    Ok(false)
                );
            }
        }
    }
}

#[test]
fn classify_contact_and_merged_sites() {
    let mut p = example(3);
    let a = crate::audit::holes(&run(&p), &p.masks[0], 65.).unwrap();
    assert_eq!(a.len(), 15);
    assert!(a
        .iter()
        .all(|f| !f.bad && f.hole.as_ref().unwrap().cd == [65.; 3]));
    p.steps[3].params.insert("bias".into(), 45.);
    let merged = crate::audit::holes(&run(&p), &p.masks[0], 65.).unwrap();
    assert!(merged
        .iter()
        .all(|f| f.bad && f.label.starts_with("홀 합병")));
}
#[test]
fn wiring_and_minimum_oxide() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 4., -1));
    p.steps.push(Step::new("deposit", 8, 3., -1));
    let v = run(&p);
    let f = crate::audit::thinnest(&v, 2, 5.).unwrap();
    assert!(f.bad && f.xyz[2] == 10);
    let net = crate::audit::Net {
        a: [0, 0, 14],
        b: [18, 18, 15],
        expected: false,
    };
    assert!(crate::audit::wiring(&v, std::slice::from_ref(&net))[0].bad);
    p.masks[0].rects[0] = [7, 0, 12, 20];
    p.steps.push(Step::new("etch", 8, 3., 0));
    let v = run(&p);
    assert!(!crate::audit::wiring(&v, std::slice::from_ref(&net))[0].bad);
    assert!(
        crate::audit::wiring(
            &v,
            &[crate::audit::Net {
                expected: true,
                ..net
            }]
        )[0]
        .bad
    );
}
#[test]
fn new_etch_and_rounding() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 10., -1));
    p.steps.push(Step::new("etch", 2, 10., 0));
    p.steps[2].params.insert("arde".into(), 1.);
    assert_eq!(run(&p).col(10, 10).len(), 15);
    p.steps[2].params.clear();
    p.steps[2].params.insert("bow".into(), 2.);
    let v = run(&p);
    assert_eq!((v.at(3, 8, 15), v.at(3, 8, 10), v.at(3, 8, 19)), (0, 2, 2));
    p.steps[2].params.insert("notch".into(), 3.);
    assert_eq!(run(&p).at(2, 8, 10), 0);
    p.steps[2].params.clear();
    p.steps[2].params.insert("corner".into(), 4.);
    assert_eq!(run(&p).col(5, 5).len(), 20);
    assert_eq!(run(&p).col(7, 7).len(), 10);
}
#[test]
fn local_deposition_epi_and_spacer() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 8., 0));
    p.steps.push(Step::new("cvd", 7, 4., -1));
    for (k, x) in [("topPct", 150.), ("side", 25.), ("bottomPct", 50.)] {
        p.steps[2].params.insert(k.into(), x);
    }
    let v = run(&p);
    assert_eq!(
        (v.col(10, 10).len(), v.col(0, 0).len(), v.col(4, 9).len()),
        (24, 12, 18)
    );
    p.steps[2] = Step::new("spacer", 6, 2., -1);
    p.steps[2].params.insert("clearPct".into(), 50.);
    let v = run(&p);
    assert_eq!(v.col(0, 0).len(), 11);
    p.steps[2].params.insert("wallLoss".into(), 1.);
    assert!(run(&p).stats()[6] < v.stats()[6]);
    p.steps[1].mat = 3;
    p.steps[2] = Step::new("epi", 19, 4., -1);
    for (k, x) in [("seedMat", 3.), ("lateralNm", 2.), ("facet", 45.)] {
        p.steps[2].params.insert(k.into(), x);
    }
    let v = run(&p);
    assert_eq!(
        (v.col(4, 10).len(), v.col(3, 10).len(), v.col(2, 10).len()),
        (21, 20, 10)
    );
}
#[test]
fn density_cmp() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 8, 10., 0));
    p.steps.push(Step::new("fill", 2, 20., -1));
    p.steps.push(Step::new("cmp", 8, 20., -1));
    for (k, x) in [("erosion", 2.), ("densityDish", 6.), ("windowNm", 2.)] {
        p.steps[3].params.insert(k.into(), x);
    }
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 18);
    assert!(v.col(5, 10).len() < 18);
    assert_eq!(v.col(0, 0).len(), 20);
}
#[test]
fn update_mesh_matches_rebuild() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 7, 6., 0));
    let v = run(&p);
    let s = Slice {
        axis: 1,
        pos: 3,
        cut: true,
        hidden: 0,
    };
    let first = Mesh::build(&v, s).unwrap();
    p.masks[0].rects[0][0] += 2;
    let updated = run(&p);
    let m = Mesh::update(
        &updated,
        s,
        [100; MATERIAL_CAP],
        None,
        None,
        Some((&v, &first)),
    )
    .unwrap();
    let full = Mesh::build(&updated, s).unwrap();
    let draw = |mesh| render(&updated, mesh, Camera::default(), 300, 220, true).0;
    assert_eq!(m.len(), full.len());
    let (a, b) = (draw(&m), draw(&full));
    assert!(a.pixels == b.pixels);
}
#[test]
fn ray_clip_oblique_and_box() {
    let v = run(&sample());
    let s = Slice::default();
    let cam = Camera {
        el: std::f32::consts::FRAC_PI_2,
        az: 0.,
        ..Default::default()
    };
    let m = Mesh::update(&v, s, [100; MATERIAL_CAP], Some([0, 0, 19, 19]), None, None).unwrap();
    let (_, f) = render(&v, &m, cam, 180, 180, false);
    assert!(f.pick(0.25, 0.25).is_some());
    assert!(f.pick(0.75, 0.75).is_none());
    let m = Mesh::update(&v, s, [100; MATERIAL_CAP], None, Some([1, 2, 5, 10]), None).unwrap();
    let (_, f) = render(&v, &m, cam, 180, 180, false);
    let (q, _) = f.pick(0.5, 0.5).unwrap();
    assert!((1.0..5.).contains(&q[0]) && (2.0..10.).contains(&q[1]));
}
#[test]
fn interrupted_engine_and_replay() {
    let p = example(3);
    let ticket: crate::runtime::Ticket = Arc::default();
    crate::runtime::begin(ticket.clone(), 1);
    let mut e = Engine::default();
    assert!(e.run(&p, 6).is_err());
    crate::runtime::begin(ticket, 0);
    assert_eq!(e.run(&p, 6).unwrap().height(), 72);
}
#[test]
fn hierarchical_path_array_gds() {
    let mut data = vec![];
    let mut record = |tag: u8, b: &[u8]| {
        data.extend_from_slice(&((b.len() + 4) as u16).to_be_bytes());
        data.extend([tag, 0]);
        data.extend_from_slice(b);
    };
    let mut units = [0; 16];
    units[8] = 57;
    // Encode a database unit of exactly 0.25 nm to the nearest GDS real.
    let mantissa = (0.25e-9_f64 * 16_f64.powi(21)).round() as u64;
    units[9..].copy_from_slice(&mantissa.to_be_bytes()[1..]);
    record(3, &units);
    let xy = |a: &[i32]| a.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<_>>();
    record(5, &[]);
    record(6, b"AA");
    record(9, &[]);
    record(13, &[0, 7]);
    record(15, &xy(&[8]));
    record(16, &xy(&[0, 4, 16, 4]));
    record(17, &[]);
    record(7, &[]);
    record(5, &[]);
    record(6, b"BB");
    record(10, &[]);
    record(18, b"AA");
    record(16, &xy(&[4, 0]));
    record(17, &[]);
    record(7, &[]);
    record(5, &[]);
    record(6, b"CC");
    record(11, &[]);
    record(18, b"BB");
    record(19, &[0, 2, 0, 1]);
    record(16, &xy(&[0, 0, 48, 0, 0, 16]));
    record(17, &[]);
    record(7, &[]);
    record(4, &[]);
    let (_, m, _) = crate::gds::decode(&data, &sample().die).unwrap();
    assert_eq!(m[0].rects.len(), 2);
    let cells: Vec<crate::gds::Instance> =
        serde_json::from_value(m[0].extra["nativeCells"].clone()).unwrap();
    assert_eq!(cells.len(), 2);
    assert_ne!(cells[0].path, cells[1].path);
    assert_eq!(cells[0].cell, cells[1].cell);
    assert_eq!(m[0].rects, vec![[1, 0, 5, 2], [7, 0, 11, 2]]);
}

#[test]
fn bundled_inspection_reports_only_the_joined_pair() {
    let p: Project = serde_json::from_str(include_str!("../examples/Inspection.json")).unwrap();
    let rows = crate::audit::holes(&run(&p), &p.masks[0], 65.).unwrap();
    assert_eq!(rows.len(), 15);
    assert_eq!(rows.iter().filter(|r| r.bad).count(), 2);
    assert!(rows[..2].iter().all(|r| r.label == "홀 합병"));
    assert_eq!(rows[0].hole.as_ref().unwrap().cd, [120., 130., 120.]);
    assert_eq!(rows[2].hole.as_ref().unwrap().cd, [65., 75., 65.]);
}

#[test]
fn physical_pitch_preserves_masks_and_dimensions() {
    let p = example(3);
    let q = p.regrid([1., 0.5, 0.1]).unwrap();
    assert_eq!(q.version, 2);
    assert_eq!((q.die.w, q.die.d, q.die.unit), (500, 780, 0.5));
    let restored: Project = serde_json::from_slice(&serde_json::to_vec(&q).unwrap()).unwrap();
    assert_eq!(restored.resampled(2.5).unwrap(), p);
    let v = run(&q);
    assert_eq!((v.height(), v.col(50, 150).len()), (1800, 650));
    let a = crate::audit::holes(&v, &q.masks[0], 65.).unwrap();
    assert_eq!(a.len(), 15);
    assert!(a.iter().all(|f| !f.bad));
    assert_eq!(v.position_nm(a[0].xyz), [50., 75., 65.]);
    let cd = a[0].hole.as_ref().unwrap().cd;
    assert!(cd.iter().all(|c| (c - 65.).abs() <= 1.));
    let local = q.region_xyz([10, 60, 80, 180], [0.1, 0.1, 0.1]).unwrap();
    let l = run(&local);
    assert_eq!(l.col(400, 450).len(), 650);
    assert_eq!(l.height(), 1800);
    assert_eq!(
        crate::audit::holes(&l, &local.masks[0], 65.).unwrap()[0]
            .hole
            .as_ref()
            .unwrap()
            .cd,
        [65.; 3]
    );
}
#[test]
fn anisotropic_slices_and_both_renderers() {
    let v = run(&sample().regrid([0.5, 1., 0.1]).unwrap());
    for axis in 0..3 {
        let s = Slice {
            axis,
            pos: 3,
            hidden: 0,
            cut: false,
        };
        let plane = crate::inspect::Plane { s, ab: None };
        let (_, a, b) = plane.span(&v, 2, 2);
        assert_eq!([a, b], if axis == 2 { [20., 20.] } else { [20., 10.] });
        let diag = crate::inspect::Plane {
            s,
            ab: Some([0, 0, 32, 12]),
        };
        assert!((diag.span(&v, 1, 1).1 - 20.).abs() < 0.01);
        for alpha in [100, 80] {
            let m = Mesh::with_opacity(&v, s, [alpha; MATERIAL_CAP]).unwrap();
            let (_, f) = render(
                &v,
                &m,
                Camera {
                    el: std::f32::consts::FRAC_PI_2,
                    az: 0.,
                    ..Default::default()
                },
                320,
                320,
                false,
            );
            let a = f.proj.project([0., 0., 100.]);
            let b = f.proj.project([40., 20., 100.]);
            assert!(((b[0] - a[0]).abs() - (b[1] - a[1]).abs()).abs() < 0.1);
            let (p, k) = f.pick(0.5, 0.485).unwrap();
            assert_eq!(k, 1);
            assert!(
                (p[0] - 20.).abs() < 0.25 && (p[1] - 10.).abs() < 0.25 && (p[2] - 100.).abs() < 0.5,
                "{p:?}"
            );
        }
    }
}
#[test]
fn trillion_and_high_z_boundaries() {
    let mut p = example(8);
    assert_eq!(p.estimate().cells, 1_000_000_000_000);
    assert!(p.validate().is_ok());
    p.die.max_z += 0.1;
    assert!(p.validate().is_err());
    let mut p = sample().regrid([1., 0.5, 0.1]).unwrap();
    p.die.max_z = 30000.;
    p.steps[0].nm = 9999.9;
    p.steps.push(Step::new("ald", 2, 0.3, -1));
    let v = run(&p);
    assert_eq!(v.height(), 100002);
    p.steps[1].nm = 0.15;
    assert!(p.validate().is_err());
    p.steps[1].nm = 0.3;
    p.die.pitch = Some([0., 0.5, 0.1]);
    assert!(p.validate().is_err());
}
#[test]
fn physical_etch_and_lateral_deposition() {
    let mut p = sample().regrid([0.5, 1., 0.1]).unwrap();
    p.steps.push(Step::new("deposit", 2, 10., -1));
    let mut s = Step::new("etch", 2, 10., 0);
    s.params.insert("arde".into(), 1.);
    p.steps.push(s);
    assert_eq!(run(&p).col(20, 10).len(), 150);
    p.steps[2].params.clear();
    p.steps[2].params.insert("bow".into(), 2.);
    let v = run(&p);
    assert_eq!(
        (
            v.at(6, 10, 150),
            v.at(5, 10, 150),
            v.at(20, 3, 150),
            v.at(20, 2, 150)
        ),
        (0, 2, 0, 2)
    );
    p.steps.pop();
    p.steps[1].mask = 0;
    p.steps.push(Step::new("ald", 4, 1., -1));
    let v = run(&p);
    assert_eq!((v.col(20, 10).len(), v.col(0, 0).len()), (210, 110));
    assert_eq!(
        (
            v.at(8, 9, 150),
            v.at(7, 9, 150),
            v.at(18, 4, 150),
            v.at(18, 3, 150)
        ),
        (4, 0, 4, 0)
    );
}
#[test]
fn irregular_checkpoint_replay_and_local_patch() {
    let mut p = example(9);
    let mut e = Engine::default();
    let v = e.run(&p, 16).unwrap();
    assert!(v.stacks.len() > 3000);
    for i in [15, 9, 7, 16] {
        let cached = e.run(&p, i).unwrap();
        let plain = Engine::default().run(&p, i).unwrap();
        assert_eq!(cached.ids, plain.ids);
        assert_eq!(cached.stacks, plain.stacks);
    }
    p.masks[15].circles[0][0] += 1.;
    let patch = e.run(&p, 16).unwrap();
    let plain = run(&p);
    assert_eq!(patch.stats(), plain.stats());
    for j in 0..plain.w * plain.d {
        assert_eq!(
            patch.stacks[patch.ids[j] as usize],
            plain.stacks[plain.ids[j] as usize]
        );
    }
}

#[test]
fn weighted_growth_matches_distance_in_nm() {
    for pitch in [
        [1., 0.5, 0.1],
        [0.2, 0.5, 0.1],
        [1., 1., 0.1],
        [0.5, 1., 0.5],
    ] {
        let mut p = sample();
        p.masks[0].rects = vec![[6, 6, 14, 14]];
        p.steps.push(Step::new("deposit", 2, 5., 0));
        p.steps.push(Step::new("ald", 4, 2., -1));
        let v = run(&p.regrid(pitch).unwrap());
        let [sx, sy, sz] = pitch.map(crate::grid::ticks);
        for y in 0..v.d {
            for x in 0..v.w {
                let dx = (60 / sx)
                    .saturating_sub(x)
                    .max((x + 1).saturating_sub(140 / sx))
                    * sx;
                let dy = (60 / sy)
                    .saturating_sub(y)
                    .max((y + 1).saturating_sub(140 / sy))
                    * sy;
                let expected = if dx + dy <= 20 { 170 - dx - dy } else { 120 };
                assert_eq!(v.col(x, y).len() * sz, expected, "{pitch:?} at {x} {y}");
            }
        }
    }
}

#[test]
fn auto_height_preserves_peak_and_legacy_limit() {
    let mut p = sample();
    p.die.max_z = 10.;
    p.steps.push(Step::new("stack", 2, 5., -1));
    p.steps.push(Step::new("cmp", 2, 12., -1));
    assert!(Engine::default().run(&p, 2).is_err());
    p.set_auto(true);
    let v = run(&p);
    assert_eq!((v.peak, v.height()), (40, 12));
    p.die.max_z = 30000.;
    assert_eq!(run(&p).bytes(), v.bytes());
    p.steps = vec![Step::new("base", 1, 10000., -1); 1];
    p.steps.extend(vec![Step::new("deposit", 2, 10000., -1); 2]);
    assert_eq!(run(&p).height(), 30000);
    p.steps.push(Step::new("deposit", 2, 1., -1));
    assert!(Engine::default().run(&p, 3).err().unwrap().contains("높이"));
}

#[test]
fn signed_coordinates_survive_crop_and_file_roundtrip() {
    let mut p = sample();
    p.set_auto(true);
    p.die = p.die.expanded([8, 11, 3, 2]).unwrap();
    p.masks[0].shift([8, 11]);
    p.steps.push(Step::new("deposit", 2, 6., 0));
    let mut q: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p, q);
    assert_eq!(run(&q).position_nm([13, 16, 1]), [5., 5., 1.]);
    let roi = q.region_xyz([3, 7, 20, 20], [0.5, 1., 0.1]).unwrap();
    let v = run(&roi);
    assert_eq!(v.position_nm([0, 0, 0]), [-5., -4., 0.]);
    assert_eq!(v.position_nm([20, 9, 100]), [5., 5., 10.]);
    assert_eq!(v.at(20, 9, 100), 2);
    q.set_auto(false);
    assert_eq!(q.version, 3);
    assert!(q.die.expanded([0, 1, 0, 0]).is_err());
    q.validate().unwrap();
}

#[test]
fn expansion_respects_trillion_cell_limit_and_memory_warning() {
    let mut p = sample();
    p.set_auto(true);
    p.die.pitch = Some([1., 1., 0.1]);
    p.die.max_z = 30000.;
    p.die = p.die.expanded([9000, 0, 980, 9980]).unwrap();
    assert_eq!(p.die.z_limit(), 10000);
    assert_eq!(p.die.max_z, 1000.);
    assert_eq!(p.die.cells(), crate::grid::MAX_CELLS);
    assert!(p.die.expanded([1, 0, 0, 0]).is_err());
    assert!(!p.estimate().risk_16gb);
    for i in 0..22 {
        let mut s = Step::new("deposit", 2, 10., 0);
        s.params.insert("dx".into(), i as f32);
        p.steps.push(s);
    }
    assert!(p.estimate().risk_16gb);
}

#[test]
fn dram_example_replays_intermediate_edits_and_mask_inversion() {
    let mut p: Project = serde_json::from_str(include_str!("../examples/DRAM-1T1C.json")).unwrap();
    assert_eq!((p.steps.len(), p.masks.len()), (23, 10));
    let mut e = Engine::default();
    let last = e.run(&p, 22).unwrap();
    assert_eq!(last.at(100, 48, 121), 5);
    assert_eq!(last.at(100, 48, 122), 4);
    assert_eq!(last.at(100, 48, 125), 7);
    assert_eq!(
        crate::engine::Volume::last_change(&p, 22, [100, 48, 125]).unwrap(),
        22
    );
    p.steps[20].nm = 307.5;
    let edited = e.run(&p, 22).unwrap();
    assert_eq!(edited.at(100, 48, 122), 5);
    assert_eq!(edited.at(100, 48, 125), 7);
    p.steps[22].invert = true;
    let inverted = e.run(&p, 22).unwrap();
    assert_eq!(inverted.at(100, 48, 125), 0);
    assert_eq!(inverted.at(0, 0, 125), 7);
    assert_eq!(
        inverted.stats(),
        Engine::default().run(&p, 22).unwrap().stats()
    );
}

#[test]
fn cmp_removes_from_global_top_and_recomputes_after_mask_change() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 8, 5., 0));
    let mut cmp = Step::new("cmp", 8, 3., -1);
    cmp.params.insert("cmpRemoval".into(), 1.);
    p.steps.push(cmp);
    let mut engine = Engine::default();
    engine.run(&p, 0).unwrap();
    let v = engine.run(&p, 2).unwrap();
    assert_eq!((v.col(0, 0).len(), v.col(8, 8).len()), (10, 12));
    p.masks[0].rects.clear();
    let v = engine.run(&p, 2).unwrap();
    assert_eq!(v.stats(), run(&p).stats());
    assert_eq!(v.col(0, 0).len(), 7);
    p.steps[2].nm = 100.;
    assert_eq!(run(&p).height(), 0);
}

#[test]
fn cmp_first_stop_film_limits_erosion_and_dishing_only_where_present() {
    let mut p = sample();
    p.steps.extend([
        Step::new("deposit", 6, 2., 0),
        Step::new("deposit", 8, 4., -1),
        Step::new("deposit", 6, 1., 0),
        Step::new("deposit", 8, 5., -1),
        Step::new("cmp", 6, 9., -1),
    ]);
    let mut engine = Engine::default();
    engine.run(&p, 4).unwrap();
    assert_eq!(engine.run(&p, 5).unwrap().height(), 9);
    p.steps[5].params.insert("stopMat".into(), 6.);
    p.steps[5].params.insert("dish".into(), 3.);
    let v = engine.run(&p, 5).unwrap();
    assert_eq!((v.col(7, 7).len(), v.col(0, 0).len()), (17, 9));
    assert_eq!(v.at(7, 7, 16), 6);
    p.steps[5].params.insert("cmpRemoval".into(), 1.);
    p.steps[5].nm = 5.;
    for (k, x) in [("densityDish", 3.), ("erosion", 4.), ("windowNm", 1.)] {
        p.steps[5].params.insert(k.into(), x);
    }
    let b: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(b, p);
    let v = run(&b);
    assert_eq!((v.col(7, 7).len(), v.col(0, 0).len()), (17, 17));
    p.steps[5].params.remove("stopMat");
    assert_eq!(run(&p).col(7, 7).len(), 13);
}

#[test]
fn cmp_options_are_validated() {
    for (key, n) in [
        ("cmpRemoval", 2.),
        ("stopMat", 0.),
        ("stopMat", 1.5),
        ("stopMat", 14.),
        ("stopMat", 20.),
    ] {
        let mut p = sample();
        p.steps.push(Step::new("cmp", 8, 10., -1));
        p.steps[1].params.insert(key.into(), n);
        assert!(p.validate().is_err());
        p.steps[1].params.insert(key.into(), 1.);
        assert!(p.validate().is_ok());
        p.steps[1].op = "deposit".into();
        assert!(p.validate().is_err());
    }
}

#[test]
fn bundled_cmp_example_matches_stop_and_absolute_modes() {
    let mut p: Project = serde_json::from_str(include_str!("../examples/CMP-Stop.json")).unwrap();
    let mut e = Engine::default();
    let heights = |v: &Volume| [37, 100].map(|x| v.coordinate(2, v.col(x, 48).len()));
    assert_eq!(heights(&e.run(&p, 22).unwrap()), [320., 320.]);
    let stopped = e.run(&p, 23).unwrap();
    assert_eq!(heights(&stopped), [260., 305.]);
    p.steps[23].params.remove("cmpRemoval");
    p.steps[23].nm = 260.;
    assert_eq!(stopped.stats(), e.run(&p, 23).unwrap().stats());
    p.steps[23].params.remove("stopMat");
    assert_eq!(heights(&e.run(&p, 23).unwrap()), [260., 260.]);
}

fn with_materials() -> Project {
    let mut p = sample();
    p.materials.0 = vec![
        Material {
            name: "Ru".into(),
            rgb: [220, 55, 122],
            kind: Kind::Conductor,
            kinetics: None,
        },
        Material {
            name: "Al₂O₃".into(),
            rgb: [95, 49, 217],
            kind: Kind::Insulator,
            kinetics: None,
        },
    ];
    p
}

#[test]
fn project_materials_validate_names_ids_and_old_format() {
    let mut p = with_materials();
    assert_eq!(p.materials.find("al2o3"), Some(21));
    assert!(!serde_json::to_string(&sample())
        .unwrap()
        .contains("customMaterials"));
    for name in ["", "sio2", "RU", "x,y", "bad\trow", "=SUM()", "21"] {
        p.materials.0[1].name = name.into();
        assert!(p.validate().is_err(), "{name}");
    }
    let mut p = with_materials();
    p.steps.push(Step::new("deposit", 22, 3., -1));
    assert!(p.validate().is_err());
    p.steps[1].mat = 20;
    p.materials.0.remove(1);
    while p.materials.len() <= MATERIAL_CAP {
        p.validate().unwrap();
        p.materials.0.push(Material {
            name: format!("Metal {}", p.materials.len()),
            ..Default::default()
        });
    }
    assert!(p.validate().is_err());
}

#[test]
fn material_palette_roundtrips_inspects_and_invalidates_cache() {
    let mut p = with_materials();
    p.steps.extend([
        Step::new("deposit", 21, 2., -1),
        Step::new("deposit", 20, 3., -1),
    ]);
    let json = serde_json::to_string(&p).unwrap();
    let q: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(q, p);
    let mut e = Engine::default();
    let v = e.run(&q, 2).unwrap();
    let a = [0, 0, 13];
    let b = [19, 19, 14];
    assert!(crate::inspect::connected(&v, a, b).unwrap());
    assert_eq!(v.stats()[20], 1200);
    assert!(crate::audit::thinnest(&v, 21, 3.).unwrap().bad);
    assert_eq!(v.materials.name(v.at(3, 3, 13) as usize), "Ru");
    assert_eq!(v.materials.rgb(20), [220, 55, 122]);
    let image = |v: &Volume, alpha| {
        let mesh = Mesh::with_opacity(v, Slice::default(), [alpha; MATERIAL_CAP]).unwrap();
        render(v, &mesh, Camera::default(), 128, 96, false).0.pixels
    };
    p.materials.0[0].rgb = [20, 190, 35];
    p.materials.0[0].kind = Kind::Other;
    let changed = e.run(&p, 2).unwrap();
    assert!(crate::inspect::connected(&changed, a, b).is_err());
    for alpha in [100, 50] {
        assert_ne!(image(&v, alpha), image(&changed, alpha));
    }
    assert_eq!(p.region([0, 0, 10, 10], 1.).unwrap().materials, p.materials);
}

#[test]
fn highest_material_id_supports_growth_stop_and_visibility() {
    let mut p = with_materials();
    while p.materials.len() < MATERIAL_CAP {
        p.materials.0.push(Material {
            name: format!("M-{}", p.materials.len()),
            ..Default::default()
        });
    }
    let mut stack = Step::new("stack", 20, 2., -1);
    stack.params.insert("secondMat".into(), 31.);
    stack.params.insert("secondNm".into(), 1.);
    let mut epi = Step::new("selective", 21, 3., -1);
    epi.params.insert("seedMat".into(), 31.);
    let mut cmp = Step::new("cmp", 21, 0., -1);
    cmp.params.insert("stopMat".into(), 31.);
    p.steps.extend([stack, epi, cmp]);
    let mut e = Engine::default();
    assert_eq!(e.run(&p, 2).unwrap().height(), 19);
    let v = e.run(&p, 3).unwrap();
    assert_eq!(v.height(), 16);
    assert_eq!(v.stats()[31], 800);
    let s = Slice {
        hidden: 1 << 31,
        ..Default::default()
    };
    assert_eq!(s.visible(31), 0);
    assert!(Mesh::build(&v, s).is_ok());
}

#[test]
fn vertical_and_profile_etch_obey_custom_stop_after_intermediate_film() {
    let mut p = with_materials();
    p.steps.extend([
        Step::new("deposit", 20, 2., -1),
        Step::new("deposit", 21, 3., -1),
        Step::new("deposit", 2, 4., -1),
    ]);
    for op in ["etch", "hole", "multi"] {
        let mut s = Step::new(op, 2, 20., -1);
        if op == "multi" {
            for i in [1, 2, 20, 21] {
                s.rates.insert(i.to_string(), 20.);
            }
        } else {
            s.params.insert("selectivity".into(), 1.);
        }
        p.steps.truncate(4);
        p.steps.push(s);
        let mut e = Engine::default();
        assert_eq!(e.run(&p, 4).unwrap().height(), 0);
        p.steps[4].params.insert("stopMat".into(), 20.);
        assert_eq!(e.run(&p, 4).unwrap().height(), 12);
        if op != "multi" {
            p.steps[4].params.insert("angle".into(), 85.);
            p.steps[4].params.insert("arde".into(), 0.1);
            assert_eq!(run(&p).height(), 12);
        }
    }
}

#[test]
fn recess_modes_and_mask_respect_local_material() {
    let mut p = sample();
    p.steps.extend([
        Step::new("deposit", 8, 6., -1),
        Step::new("deposit", 8, 4., 0),
        Step::new("recess", 8, 7., 0),
    ]);
    let v = run(&p);
    assert_eq!((v.col(7, 7).len(), v.col(0, 0).len()), (13, 16));
    p.steps[3].params.insert("recessTarget".into(), 1.);
    p.steps[3].nm = 13.;
    assert_eq!(run(&p).stats(), v.stats());
    p.steps[3].nm = 0.;
    let v = run(&p);
    assert_eq!((v.col(7, 7).len(), v.col(0, 0).len()), (10, 16));
}

#[test]
fn bundled_ru_stop_example_limits_only_patterned_conductor() {
    let mut p: Project = serde_json::from_str(include_str!("../examples/Ru-Stop.json")).unwrap();
    let v = run(&p);
    assert_eq!(v.materials.name(20), "Ru");
    assert_eq!(v.materials.kind(21), Kind::Insulator);
    let mut masked = p.steps[4].clone();
    masked.params.remove("stopMat");
    p.steps[4] = masked;
    let without = run(&p);
    let sites = crate::engine::pattern(&p, &p.steps[4]);
    let mut counts = [0; 3];
    for (i, &open) in sites.iter().enumerate() {
        let (x, y) = (i % v.w, i / v.w);
        let col = v.col(x, y);
        if !open {
            assert_eq!(col.last(), Some(&21));
            counts[0] += 1;
        } else if col.last() == Some(&20) {
            assert_eq!(col.len(), 52);
            assert_eq!(without.col(x, y).len(), 48);
            counts[1] += 1;
        } else {
            assert_eq!(col.len(), 40);
            counts[2] += 1;
        }
    }
    assert!(counts.into_iter().all(|n| n > 0));
}

fn tuned(op: &str, m: u8, nm: f32, mask: i32, params: &[(&str, f32)]) -> Step {
    let mut s = Step::new(op, m, nm, mask);
    for &(k, v) in params {
        s.params.insert(k.into(), v);
    }
    s
}
#[test]
fn metal_bottom_growth_requires_seed_and_can_avoid_pinch_off() {
    let p: Project = serde_json::from_str(include_str!("../examples/Cu-Fill.json")).unwrap();
    let v = run(&p);
    assert_eq!(v.col(24, 60).len(), 66);
    assert_eq!(v.col(80, 60).len(), 28);
    assert_eq!(v.at(24, 60, 65), 8);
    assert_eq!(v.at(80, 60, 65), 0);
    assert_eq!(crate::compressed::voids(&v).unwrap(), (0, 0));
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 8., 0));
    p.steps.push(tuned(
        "metal",
        8,
        4.,
        -1,
        &[("bottomPct", 150.), ("topPct", 25.), ("side", 0.)],
    ));
    let v = run(&p);
    assert_eq!((v.col(0, 0).len(), v.col(10, 10).len()), (16, 19));
    // A previously deposited Cu layer alone is not an active seed.
    p.steps.push(tuned("metal", 8, 2., -1, &[("seedMat", 18.)]));
    assert_eq!(v.stats(), run(&p).stats());
}
#[test]
fn release_enters_only_by_windows_and_recedes_under_cap() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 4., -1));
    p.steps
        .push(tuned("release", 2, 3., 0, &[("undercut", 1.)]));
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 11);
    assert_eq!(v.col(4, 10).len(), 12);
    assert_eq!(v.col(3, 10).len(), 13);
    assert_eq!(v.col(2, 10).len(), 14);
    p.steps[2].params.clear();
    assert_eq!(run(&p).col(4, 10).len(), 14);
    let p: Project = serde_json::from_str(include_str!("../examples/Release.json")).unwrap();
    let v = run(&p);
    assert_eq!(v.at(23, 60, 38), 0);
    assert_eq!(v.at(23, 60, 41), 6);
    assert_eq!(v.at(150, 60, 38), 2);
    assert_eq!(crate::compressed::voids(&v).unwrap(), (0, 0));
}
#[test]
fn resist_planarity_development_scum_and_pr_loss() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 6., 0));
    p.steps
        .push(tuned("resist", 9, 3., -1, &[("planarPct", 100.)]));
    let v = run(&p);
    assert_eq!((v.col(0, 0).len(), v.col(10, 10).len()), (19, 19));
    p.steps.push(Step::new("expose", 9, 1., 0));
    p.steps
        .push(tuned("develop", 9, 1., -1, &[("residueNm", 1.)]));
    let v = run(&p);
    assert_eq!((v.col(0, 0).len(), v.col(10, 10).len()), (19, 17));
    assert_eq!(v.at(10, 10, 16), 9);
    p.steps.push(tuned(
        "hole",
        2,
        4.,
        -1,
        &[("prRatio", 2.), ("overPct", 50.)],
    ));
    let v = run(&p);
    assert_eq!((v.col(0, 0).len(), v.col(10, 10).len()), (16, 12));
    p.steps[4].negative = true;
    p.steps.truncate(5);
    let v = run(&p);
    assert_eq!((v.col(0, 0).len(), v.col(10, 10).len()), (11, 19));
}
#[test]
fn material_selectivity_overetch_stop_and_incremental_replay() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 6, 4., 0));
    p.steps.push(Step::new("deposit", 2, 2., -1));
    let mut etch = tuned("etch", 2, 4., -1, &[("overPct", 50.), ("selectivity", 1.)]);
    etch.ratios.insert(6, 2.);
    etch.ratios.insert(1, 4.);
    p.steps.push(etch);
    let mut engine = Engine::default();
    let v = engine.run(&p, 3).unwrap();
    assert_eq!((v.col(0, 0).len(), v.col(10, 10).len()), (9, 12));
    p.steps[3].ratios.insert(6, 1.);
    assert_eq!(engine.run(&p, 3).unwrap().col(10, 10).len(), 10);
    p.steps[3].params.insert("stopMat".into(), 6.);
    assert_eq!(engine.run(&p, 3).unwrap().col(10, 10).len(), 14);
    assert_eq!(
        serde_json::from_str::<Project>(&serde_json::to_string(&p).unwrap()).unwrap(),
        p
    );
}
#[test]
fn polish_ratios_compete_for_budget_and_respect_stop() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 6, 2., -1));
    p.steps.push(Step::new("deposit", 8, 4., -1));
    let mut cmp = tuned("cmp", 8, 12., -1, &[("stopMat", 6.)]);
    cmp.ratios.insert(8, 50.);
    p.steps.push(cmp);
    assert_eq!(run(&p).height(), 14);
    p.steps[3].ratios.insert(8, 200.);
    assert_eq!(run(&p).height(), 12);
    p.steps[3].params.clear();
    p.steps[3].ratios.insert(6, 50.);
    assert_eq!(run(&p).height(), 11);
    p.steps[3].ratios.insert(6, 0.);
    assert_eq!(run(&p).height(), 12);
}
#[test]
fn ald_rounds_once_and_limits_recess_growth() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 8., 0));
    p.steps.push(tuned(
        "ald",
        4,
        1.,
        -1,
        &[("cycles", 40.), ("gpcNm", 0.1), ("deepPct", 50.)],
    ));
    let v = run(&p);
    assert_eq!((v.col(0, 0).len(), v.col(10, 10).len()), (12, 22));
    assert_eq!(v.at(3, 10, 14), 4);
    assert_eq!(v.at(2, 10, 14), 0);
    p.steps[2].params.insert("cycles".into(), 1.);
    assert!(p.validate().is_err());
}
#[test]
fn tilted_pvd_shadows_reverse_with_source() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 6., 0));
    p.steps
        .push(tuned("pvd", 8, 2., -1, &[("tilt", 45.), ("side", 0.)]));
    for (dir, lit, dark) in [
        (0., (4, 10), (15, 10)),
        (1., (15, 10), (4, 10)),
        (2., (10, 4), (10, 15)),
        (3., (10, 15), (10, 4)),
    ] {
        p.steps[2].params.insert("direction".into(), dir);
        let v = run(&p);
        assert_eq!(v.col(lit.0, lit.1).len(), 12);
        assert_eq!(v.col(dark.0, dark.1).len(), 10);
    }
}
#[test]
fn thermal_oxide_expands_and_consumes_both_faces() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 1, 8., 0));
    p.steps.push(tuned(
        "oxide",
        2,
        4.,
        -1,
        &[("consumePct", 50.), ("wallNm", 4.)],
    ));
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 20);
    assert_eq!(v.at(10, 10, 15), 1);
    assert_eq!(v.at(10, 10, 16), 2);
    assert_eq!(v.at(2, 10, 14), 0);
    for x in 3..7 {
        assert_eq!(v.at(x, 10, 14), 2);
    }
    assert_eq!(v.at(7, 10, 14), 1);
    assert_eq!(v.at(0, 0, 8), 2);
    assert_eq!(v.col(0, 0).len(), 12);
}
#[test]
fn spacer_foot_and_rim_are_independent() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 8., 0));
    p.steps.push(tuned("spacer", 6, 3., -1, &[("footNm", 1.)]));
    let a = run(&p);
    assert_eq!(a.col(0, 0).len(), 11);
    assert_eq!(a.col(10, 10).len(), 18);
    p.steps[2].params.insert("cornerNm".into(), 2.);
    let b = run(&p);
    assert!(b.stats()[6] < a.stats()[6]);
    assert_eq!(b.col(0, 0).len(), 11);
}
#[test]
fn three_film_period_and_single_cap_survive_json_and_replay() {
    let mut p = sample();
    let mut s = tuned(
        "stack",
        2,
        2.,
        0,
        &[("secondMat", 6.), ("secondNm", 1.), ("cycles", 2.)],
    );
    s.films.push(Film { mat: 5, nm: 1. });
    s.cap = Some(Film { mat: 8, nm: 2. });
    p.steps.push(s);
    let mut p: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let mut e = Engine::default();
    let v = e.run(&p, 1).unwrap();
    assert_eq!(&v.col(10, 10)[10..], &[2, 2, 6, 5, 2, 2, 6, 5, 8, 8]);
    assert_eq!(v.col(0, 0).len(), 10);
    p.steps[1].films[0].mat = 4;
    assert_eq!(e.run(&p, 1).unwrap().at(10, 10, 13), 4);
    p.steps[1].films[0].nm = 0.5;
    assert!(p.validate().is_err());
    p.steps[1].films[0].nm = 500.;
    assert!(p.validate().is_err());
}

#[test]
fn covered_side_of_isolated_feature_is_protected_during_release() {
    let mut p = sample();
    p.masks.push(Mask {
        name: "edge".into(),
        rects: vec![[0, 0, 2, 2]],
        ..Default::default()
    });
    p.steps.push(Step::new("deposit", 2, 6., 0));
    p.steps
        .push(tuned("release", 2, 3., 1, &[("undercut", 1.)]));
    assert_eq!(run(&p).stats()[2], 600);
}

#[test]
fn unseeded_mouth_closure_and_bottom_up_void_control() {
    let mut p = sample();
    // Etch through a small hole in the cap, then remove the wider sacrificial layer.
    p.steps.push(Step::new("deposit", 2, 6., -1));
    p.steps.push(Step::new("deposit", 6, 2., -1));
    p.masks[0].rects[0] = [8, 8, 12, 12];
    p.steps.push(Step::new("etch", 6, 2., 0));
    p.steps.push(Step::new("release", 2, 30., -1));
    p.steps.push(tuned(
        "metal",
        8,
        2.,
        -1,
        &[("bottomPct", 0.), ("topPct", 0.), ("side", 100.)],
    ));
    let v = run(&p);
    let (n, _, site) = crate::compressed::void_report(&v).unwrap();
    let [x, y, z] = site.unwrap();
    assert!(n > 0);
    assert_eq!(v.at(x, y, z), 0);
    p.steps[5] = tuned(
        "metal",
        8,
        4.,
        -1,
        &[("bottomPct", 200.), ("topPct", 0.), ("side", 0.)],
    );
    let v = run(&p);
    assert_eq!(crate::compressed::void_report(&v).unwrap(), (0, 0, None));
    assert_eq!(v.at(10, 10, 17), 8);
}

#[test]
fn multi_rates_angle_and_arde_bound_actual_removed_depth() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 6, 4., -1));
    p.steps.push(Step::new("deposit", 2, 4., -1));
    let mut s = tuned("multi", 7, 1., 0, &[("seconds", 10.), ("stopMat", 1.)]);
    s.rates.insert("2".into(), 60.);
    s.rates.insert("6".into(), 30.);
    s.rates.insert("1".into(), 120.);
    p.steps.push(s);
    let mut e = Engine::default();
    let flat = e.run(&p, 3).unwrap();
    assert_eq!(flat.col(10, 10).len(), 11);
    p.steps[3].params.insert("angle".into(), 45.);
    let angled = e.run(&p, 3).unwrap();
    assert_eq!(angled.col(5, 10).len(), 17);
    assert_eq!(angled.col(10, 10).len(), 13);
    assert_eq!(angled.col(3, 10).len(), 18);
    p.steps[3].params.insert("angle".into(), 90.);
    p.steps[3].params.insert("arde".into(), 1.);
    // Four cells of oxide cost 4.6 s. The following two cost 2.8 and 3.0 s.
    let slowed = e.run(&p, 3).unwrap();
    assert_eq!(slowed.col(10, 10).len(), 13);
    p.steps[3].params.insert("seconds".into(), 100.);
    assert_eq!(e.run(&p, 3).unwrap().col(10, 10).len(), 10);
    p.steps[3].rates.insert("2".into(), 0.);
    assert_eq!(run(&p).col(10, 10).len(), 18);
}
#[test]
fn local_reference_uses_real_nearby_surfaces_and_skips_missing_sites() {
    let mut p: Project =
        serde_json::from_str(include_str!("../examples/Local-Recess.json")).unwrap();
    let v = run(&p);
    assert_eq!((v.col(25, 60).len(), v.col(115, 60).len()), (46, 62));
    assert_eq!((v.col(10, 60).len(), v.col(100, 60).len()), (52, 68));
    p.steps[5].params.insert("reachNm".into(), 5.);
    let v = run(&p);
    assert_eq!(v.col(25, 60).len(), 76);
    assert_eq!(v.col(14, 60).len(), 46);
    p.steps[5].params.insert("referenceMat".into(), 8.);
    assert_eq!(run(&p).col(14, 60).len(), 76);
    p.steps[5].params.insert("referenceMat".into(), 7.);
    assert!(p.validate().is_err());
    p.steps[5].params.insert("referenceMat".into(), 2.);
    p.steps[5].params.insert("recessTarget".into(), 1.);
    assert!(p.validate().is_err());
}
#[test]
fn reference_search_honors_xy_pitch() {
    let p = sample().regrid([2.5, 1., 1.]).unwrap();
    let v = run(&p);
    let mut sites = vec![(u32::MAX, u32::MAX); v.ids.len()];
    sites[1] = (0, 1);
    sites[2 * v.w] = (0, 2);
    crate::engine::nearest_xy(&v, &mut sites).unwrap();
    assert_eq!(sites[0], (20, 2));
    assert_eq!(sites[v.w + 1], (10, 1));
}
#[test]
fn pr_depth_limits_and_partial_ash_leave_material_intact() {
    let mut p = sample();
    p.steps.extend([
        Step::new("resist", 9, 8., -1),
        tuned("expose", 9, 1., 0, &[("exposeNm", 3.)]),
        Step::new("develop", 9, 1., -1),
        tuned("ash", 9, 1., -1, &[("ashNm", 2.)]),
    ]);
    let a = Engine::default().run(&p, 2).unwrap();
    assert_eq!(&a.col(9, 9)[10..], &[9, 9, 9, 9, 9, 14, 14, 14]);
    let v = run(&p);
    assert_eq!((v.col(10, 10).len(), v.col(0, 0).len()), (13, 16));
    assert_eq!(v.stats()[14], 0);
    p.steps[4].params.clear();
    assert_eq!(run(&p).height(), 10);
    p.steps[2].params.insert("exposeNm".into(), 0.5);
    assert!(p.validate().is_err());
}
#[test]
fn selective_two_seeds_and_background_film_are_distinct() {
    let mut p = sample();
    p.masks.push(Mask {
        name: "M2".into(),
        rects: vec![[0, 0, 4, 4]],
        ..Default::default()
    });
    p.steps.extend([
        Step::new("deposit", 6, 3., 0),
        Step::new("deposit", 2, 3., 1),
        tuned(
            "selective",
            7,
            10.,
            -1,
            &[("extraSeed", 6.), ("leakPct", 20.)],
        ),
    ]);
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 23);
    assert_eq!(v.col(16, 16).len(), 20);
    assert_eq!(v.col(0, 0).len(), 15);
    p.steps[3].params.clear();
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 13);
    assert_eq!(v.col(0, 0).len(), 13);
}
#[test]
fn cvd_blends_intermediate_plateau_coverage() {
    let mut p = sample();
    p.masks.push(Mask {
        name: "low".into(),
        rects: vec![[0, 0, 4, 4]],
        ..Default::default()
    });
    p.steps.extend([
        Step::new("deposit", 6, 10., 0),
        Step::new("deposit", 2, 5., 1),
        tuned(
            "cvd",
            7,
            10.,
            -1,
            &[
                ("topPct", 100.),
                ("bottomPct", 20.),
                ("blendNm", 10.),
                ("side", 0.),
            ],
        ),
    ]);
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 30);
    assert_eq!(v.col(0, 0).len(), 21);
    assert_eq!(v.col(19, 19).len(), 12);
}

#[test]
fn clipped_mesh_matches_full_sections() {
    let mut p = sample();
    p.steps.extend([
        Step::new("deposit", 2, 8., 0),
        Step::new("deposit", 5, 3., -1),
    ]);
    let v = run(&p);
    for hidden in [0, 1 << 2] {
        let full = Mesh::build(
            &v,
            Slice {
                hidden,
                ..Default::default()
            },
        )
        .unwrap();
        for axis in 0..2 {
            for pos in [0, 4, 8, 19] {
                let s = Slice {
                    axis,
                    pos,
                    cut: true,
                    hidden,
                };
                let cut = full.clipped(&v, s, [100; MATERIAL_CAP]).unwrap();
                let reference = Mesh::build(&v, s).unwrap();
                let image = |mesh| {
                    render(&v, mesh, Camera::default(), 290, 170, false)
                        .0
                        .pixels
                };
                let diff = image(&cut)
                    .into_iter()
                    .zip(image(&reference))
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(diff, 0, "axis {axis} pos {pos} hidden {hidden}");
            }
        }
    }
}
#[test]
fn wet_rates_and_cmp_density_change_actual_layers() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 6., 0));
    let mut wet = Step::new("wet", 2, 4., -1);
    wet.ratios.insert(1, 50.);
    p.steps.push(wet);
    let v = run(&p);
    assert_eq!(v.col(0, 0).len(), 8);
    assert_eq!(v.col(9, 9).len(), 12);
    p.steps[2] = tuned("cmp", 2, 14., -1, &[("densityPct", 100.)]);
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 12);
    assert_eq!(v.col(0, 0).len(), 10);
}
#[test]
fn lateral_epi_and_depth_ald() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 3, 8., 0));
    p.steps.push(tuned(
        "epi",
        19,
        4.,
        -1,
        &[
            ("seedMat", 3.),
            ("lateralNm", 2.),
            ("facet", 45.),
            ("epiY", 0.),
        ],
    ));
    let v = run(&p);
    assert_eq!(v.col(4, 9).last(), Some(&19));
    assert_eq!(v.col(9, 4).last(), Some(&1));
    p.steps[2] = tuned("ald", 4, 4., -1, &[("blendNm", 16.), ("deepPct", 0.)]);
    let v = run(&p);
    assert_eq!(v.col(10, 10).len(), 22);
    assert_eq!(v.col(0, 0).len(), 12);
}
#[test]
fn compressed_stripes_match_one_worker() {
    let mut p = sample();
    p.die.w = 160;
    p.die.d = 128;
    p.masks[0].rects = vec![[10, 27, 86, 120], [93, 30, 110, 124]];
    p.steps.push(Step::new("deposit", 2, 9., 0));
    p.steps.push(tuned(
        "ald",
        4,
        3.,
        -1,
        &[("blendNm", 9.), ("deepPct", 45.)],
    ));
    let mut wet = Step::new("wet", 4, 3., -1);
    wet.ratios.insert(2, 60.);
    p.steps
        .extend([wet, tuned("metal", 8, 3., -1, &[("bottomPct", 150.)])]);
    let simulate = |n| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
            .install(|| run(&p))
    };
    let a = simulate(1);
    let b = simulate(4);
    assert_eq!(a.stacks, b.stacks);
    assert_eq!(a.ids, b.ids);
}
#[test]
fn cvd_seal_on_undercut() {
    let mut v = (*run(&sample())).clone();
    v.stacks = vec![
        vec![1; 12],
        vec![1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1],
        vec![1; 2],
    ];
    for y in 4..16 {
        for x in 4..16 {
            v.ids[y * 20 + x] = if (9..11).contains(&x) && (9..11).contains(&y) {
                2
            } else {
                1
            };
        }
    }
    assert_eq!(crate::compressed::voids(&v).unwrap().0, 0);
    let s = tuned(
        "cvd",
        4,
        2.,
        -1,
        &[("side", 100.), ("topPct", 0.), ("bottomPct", 0.)],
    );
    crate::compressed::apply(&mut v, &s, 2, &[], 128).unwrap();
    assert_eq!(v.seal_nm, Some(1.));
    assert!(crate::compressed::voids(&v).unwrap().0 > 0);
}
#[test]
fn incremental_mask_prefix_before_ald_matches_replay() {
    let mut p = sample();
    p.steps
        .extend([Step::new("deposit", 2, 6., 0), Step::new("ald", 5, 2., -1)]);
    let mut engine = Engine::default();
    engine.run(&p, 2).unwrap();
    p.masks[0].rects[0][0] += 2;
    let patched = engine.run(&p, 2).unwrap();
    assert!(engine.costs[1].as_ref().unwrap().partial);
    let fresh = run(&p);
    for i in 0..400 {
        assert_eq!(patched.col(i % 20, i / 20), fresh.col(i % 20, i / 20));
    }
}
#[test]
fn rounded_spacer_retains_more_of_the_upper_rim() {
    let mut p = sample();
    p.steps.extend([
        Step::new("deposit", 2, 10., 0),
        tuned("spacer", 6, 4., -1, &[("cornerNm", 4.)]),
    ]);
    let bevel = run(&p);
    p.steps[2].params.insert("roundRim".into(), 1.);
    let arc = run(&p);
    assert!(arc.stats()[6] > bevel.stats()[6]);
    assert_eq!(arc.stats()[2], bevel.stats()[2]);
}

#[test]
fn precision_corner_and_wet_front() {
    let mut p = sample();
    p.die.w = 80;
    p.die.d = 80;
    p.masks[0].rects = vec![[20, 20, 40, 40]];
    p.steps.extend([
        Step::new("deposit", 2, 40., 0),
        tuned("ald", 4, 10., -1, &[("euclidean", 1.)]),
    ]);
    let v = run(&p);
    assert_eq!(v.at(46, 46, 25), 4);
    assert_eq!(v.at(47, 47, 25), 0);
    assert_eq!(v.at(49, 30, 25), 4);
    p.steps[2] = tuned("wet", 2, 3., -1, &[("euclidean", 1.)]);
    let v = run(&p);
    assert_eq!(v.col(30, 30).len(), 47);
    assert_eq!(v.col(22, 30).len(), 10);
    assert_eq!(v.col(23, 30).len(), 47);
}

#[test]
fn dram_surface_and_missing_insulator() {
    let mut p: Project = serde_json::from_str(include_str!("../examples/DRAM-1T1C.json")).unwrap();
    let v = run(&p);
    let area = crate::metrology::area(&v, [5, 4]);
    assert!(
        (area.smooth / 31337.39 - 1.).abs() < 0.045,
        "{}",
        area.smooth
    );
    println!("curved area {} grid {}", area.smooth, area.raw);
    assert_eq!(area.raw, 38850.);
    let gap = crate::metrology::isolation(&v, [5, 7], 4).unwrap();
    assert!(!gap.missing);
    assert_eq!(gap.film, 7.5);
    p.steps[20].nm = 312.5;
    let short = crate::metrology::isolation(&run(&p), [5, 7], 4).unwrap();
    assert!(short.missing);
    assert_eq!(short.distance, 0.);
    p.steps[21] = tuned("ald", 4, 7.5, -1, &[("euclidean", 1.)]);
    let v = run(&p);
    assert_eq!(v.at(100, 48, 125), 4);
    assert_eq!(crate::metrology::area(&v, [5, 7]).raw, 0.);
}
#[test]
fn integrated_storage_nodes_keep_separation_and_support() {
    for (pillar, json) in [
        (false, include_str!("../examples/DRAM-Cylinder.json")),
        (true, include_str!("../examples/DRAM-Pillar.json")),
    ] {
        let p: Project = serde_json::from_str(json).unwrap();
        let mut e = Engine::default();
        let etched = e.run(&p, 24).unwrap();
        assert_eq!(etched.col(100, 48).last(), Some(&8));
        let released = e.run(&p, 31).unwrap();
        assert_eq!(released.stats()[20], 0);
        assert_eq!(released.at(100, 48, 100), if pillar { 5 } else { 0 });
        assert_eq!(released.at(130, 48, 130), 6);
        assert_eq!(released.at(130, 25, 130), 0);
        let v = e.run(&p, p.steps.len() - 1).unwrap();
        assert!(crate::metrology::area(&v, [5, 8]).landing > 0.);
        assert_eq!(crate::metrology::area(&v, [5, 7]).raw, 0.);
        assert!(crate::metrology::area(&v, [4, 5]).raw > 10000.);
    }
}
#[test]
fn calibrated_contour_and_pr_profile() {
    let mut p = sample();
    p.steps.push(tuned(
        "etch",
        1,
        8.,
        0,
        &[
            ("profileCd", 1.),
            ("topCd", 10.),
            ("midCd", 8.),
            ("bottomCd", 4.),
        ],
    ));
    let v = run(&p);
    let width = |z| (0..20).filter(|&x| v.at(x, 10, z) == 0).count();
    assert_eq!((width(9), width(6), width(2)), (10, 8, 4));
    p.steps.truncate(1);
    p.steps.extend([
        Step::new("resist", 9, 4., -1),
        tuned("expose", 9, 1., 0, &[("prAngle", 60.)]),
        Step::new("develop", 9, 1., -1),
    ]);
    let v = run(&p);
    assert_eq!(v.at(5, 10, 13), 0);
    assert_eq!(v.at(5, 10, 10), 9);
}

#[test]
fn smooth_normals_leave_picks_unchanged() {
    let mut p = sample();
    p.steps.push(Step::new("etch", 1, 5., 0));
    let v = run(&p);
    let m = Mesh::build(&v, Slice::default()).unwrap();
    let (raw, a) = render(&v, &m, Camera::default(), 240, 160, true);
    let (smooth, b) = render_surface(&v, &m, Camera::default(), 240, 160, true, true);
    assert_ne!(raw.pixels, smooth.pixels);
    for x in 0..240 {
        for y in 0..160 {
            let (u, w) = (x as f32 / 240., y as f32 / 160.);
            assert_eq!(a.pick(u, w), b.pick(u, w));
        }
    }
}
#[test]
fn thermal_growth_consumes_si_and_profile_rotates() {
    let mut p = sample();
    p.steps.push(tuned(
        "oxide",
        2,
        5.,
        -1,
        &[("euclidean", 1.), ("consumePct", 40.)],
    ));
    let v = run(&p);
    assert_eq!(&v.col(10, 10)[7..], &[1, 2, 2, 2, 2, 2]);
    p.masks[0].rects[0] = [4, 8, 16, 12];
    p.steps[1] = tuned("etch", 1, 7., 0, &[("profileCd", 1.), ("twist", 90.)]);
    let v = run(&p);
    assert_eq!(v.at(5, 10, 9), 0);
    assert_eq!(v.at(5, 10, 3), 1);
    assert_eq!(v.at(10, 5, 3), 0);
}

#[test]
fn scattered_pvd_and_mouth_overhang_change_film() {
    let mut p = sample();
    p.steps.push(Step::new("deposit", 2, 6., 0));
    p.steps.push(tuned(
        "pvd",
        8,
        4.,
        -1,
        &[
            ("tilt", 45.),
            ("side", 0.),
            ("spreadDeg", 15.),
            ("scatterPct", 50.),
        ],
    ));
    let v = run(&p);
    assert_eq!(v.col(4, 10).len(), 14);
    assert_eq!(v.col(15, 10).len(), 12);
    p.steps[1] = Step::new("etch", 1, 8., 0);
    p.steps[2] = tuned(
        "cvd",
        4,
        2.,
        -1,
        &[
            ("side", 100.),
            ("topPct", 0.),
            ("bottomPct", 0.),
            ("overhangPct", 100.),
        ],
    );
    let v = run(&p);
    assert_eq!(v.at(8, 10, 9), 4);
    assert_eq!(v.at(8, 10, 3), 0);
    assert_eq!(v.at(6, 10, 3), 4);
}
#[test]
fn wider_cmp_feature_has_more_dishing() {
    let mut p = sample();
    p.masks[0].rects = vec![[1, 1, 3, 18], [6, 1, 18, 18]];
    p.steps.push(Step::new("deposit", 8, 12., 0));
    p.steps.push(tuned(
        "cmp",
        8,
        20.,
        -1,
        &[("widthDish", 8.), ("windowNm", 6.)],
    ));
    let v = run(&p);
    assert!(v.col(2, 10).len() > v.col(10, 10).len());
}

#[path = "physics_tests.rs"]
mod physics_tests;
