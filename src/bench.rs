use crate::{
    engine::Engine,
    model::example,
    render::{self, Camera, Mesh, Slice},
};
use std::time::Instant;
pub fn run() -> String {
    let mut report = format!(
        "{} {} · {} CPU threads\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        rayon::current_num_threads()
    );
    for index in 0..14 {
        let p = match index {
            11 => serde_json::from_str(include_str!("../examples/Physics-Etch.json")).unwrap(),
            12 => serde_json::from_str(include_str!("../examples/Physics-DRAM.json")).unwrap(),
            13 => serde_json::from_str(include_str!("../examples/Physics-NAND.json")).unwrap(),
            9 => serde_json::from_str(include_str!("../examples/DRAM-Cylinder.json")).unwrap(),
            10 => serde_json::from_str(include_str!("../examples/DRAM-Pillar.json")).unwrap(),
            _ => example(if index >= 4 { index + 1 } else { index }),
        };
        let start = Instant::now();
        let mut engine = Engine::default();
        let v = engine.run(&p, p.steps.len() - 1).unwrap();
        let calc = start.elapsed().as_secs_f64() * 1000.;
        if index == 7 {
            assert_eq!(v.w * v.d * v.height(), 1_000_000_000_000);
            for &[x, y, _] in &p.masks[0].circles {
                assert_eq!(v.col(x as usize, y as usize).len(), 1000);
            }
        } else if (4..7).contains(&index) {
            assert_eq!(v.col(128, 128).len(), 100);
            assert_eq!(v.height(), 100 + p.steps[2].nm as usize);
        }
        let start = Instant::now();
        let s = Slice {
            axis: 1,
            pos: match index {
                4..=6 => 896,
                7 => 7 * v.d / 16,
                _ => v.d / 2,
            },
            cut: true,
            hidden: 0,
        };
        let mesh = Mesh::build(&v, s).unwrap();
        let build = start.elapsed().as_secs_f64() * 1000.;
        let mut times = vec![];
        for i in 0..32 {
            let start = Instant::now();
            let c = Camera {
                az: 0.03 + i as f32 * 0.098,
                ..Default::default()
            };
            let (image, _) = render::render(&v, &mesh, c, 900, 450, false);
            std::hint::black_box(image);
            if i >= 2 {
                times.push(start.elapsed().as_secs_f64() * 1000.)
            }
        }
        times.sort_by(f64::total_cmp);
        let reuse = if v.ids.len() >= 32768 {
            let full = Mesh::build(&v, Slice::default()).unwrap();
            let mut cuts = Vec::new();
            for i in 0..9 {
                let now = Instant::now();
                let Some(cut) = full.clipped(
                    &v,
                    Slice {
                        pos: v.d * (i + 1) / 10,
                        ..s
                    },
                    [100; crate::model::MATERIAL_CAP],
                ) else {
                    break;
                };
                std::hint::black_box(cut);
                cuts.push(now.elapsed().as_secs_f64() * 1000.);
            }
            cuts.sort_by(f64::total_cmp);
            cuts.get(4)
                .map(|n| format!(" | cached Y cut p50 {n:.2} ms"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        report.push_str(&format!("{} | {} stacks | {} cells | {:.3} MiB stacks+IDs | {:.2} ms process | {} faces, {:.2} ms mesh | 900x450 CPU raster p50 {:.2} ms, p95 {:.2} ms{reuse}\n",p.name,v.stacks.len(),v.w*v.d*v.height(),v.bytes()as f64/1048576.,calc,mesh.len(),build,times[15],times[28]));
    }
    report
}
