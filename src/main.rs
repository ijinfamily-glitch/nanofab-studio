#![cfg_attr(windows, windows_subsystem = "windows")]
mod engine;
mod gds;
mod model;
mod platform;
mod render;
mod ui;
fn main() {
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(16);
    rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .build_global()
        .unwrap();
    if std::env::args_os().nth(1).is_some_and(|a| a == "--bench") {
        let result = bench::run();
        println!("{result}");
        std::fs::write("NanoFab-bench.txt", result).unwrap();
        return;
    }
    platform::run(std::env::args_os().nth(1).map(Into::into));
}
mod bench;
#[cfg(test)]
mod tests;
