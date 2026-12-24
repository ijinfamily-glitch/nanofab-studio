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
        assert!(v.height() <= 12, "{op}")
    }
}
