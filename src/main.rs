#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(test)]
mod audit;
mod compressed;
mod distance;
mod engine;
mod gds;
mod grid;
mod inspect;
mod kinetics;
mod limit;
#[cfg(test)]
mod metrology;
mod model;
mod outline;
mod platform;
mod recovery;
mod render;
mod runtime;
mod ui;
fn main() {
    let limited = limit::install();
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(16);
    // Reserve two logical CPUs on 16-thread desktops for the event loop and OS.
    let workers =
        if workers == 16 && std::thread::available_parallelism().is_ok_and(|n| n.get() < 18) {
            14
        } else {
            workers
        };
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
    platform::run(std::env::args_os().nth(1).map(Into::into), limited);
}
mod bench;
#[cfg(test)]
mod tests;
