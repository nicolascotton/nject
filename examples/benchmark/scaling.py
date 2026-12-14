"""Measure downstream compile time, executable size and iteration. Run with Python 3."""

import argparse
from pathlib import Path
import statistics
import subprocess
import tempfile
import time


def fixture(count, case):
    if case == "iterate":
        exports = [f"#[export(u64, self.0[{i}])]" for i in range(count)]
        body = f"""
    let p = App(Values(black_box(std::array::from_fn(|i| i as u64))));
    let loops = 1_000_000 / {count};
    for mode in ["sum", "reverse", "partial", "loop", "nth"] {{
        let mut times = [0.; 7];
        for sample in &mut times {{
            let start = std::time::Instant::now();
            for _ in 0..loops {{
                let mut it = black_box(&p).iter::<u64>();
                black_box(match mode {{
                    "sum" => it.sum::<u64>(),
                    "reverse" => it.rev().sum(),
                    "partial" => {{ it.next(); it.next_back(); it.sum() }},
                    "loop" => {{ let mut sum = 0; for value in it {{ sum += value; }} sum }},
                    _ => it.nth(black_box({count}/2)).unwrap(),
                }});
            }}
            *sample = start.elapsed().as_nanos() as f64 / loops as f64;
        }}
        times.sort_by(f64::total_cmp);
        print!(" {{mode}}={{:.2}}ns", times[3]);
    }}"""
    else:
        exports = [f"#[export(D<{i}>, |x: u32| D(x + {i}))]" for i in range(count)]
        body = "let p = App(Values([1; COUNT]));\n" + "\n".join(
            f"black_box(p.provide::<D<{i}>>().0);" for i in range(count)
        )
    return """#![allow(dead_code)]
use std::hint::black_box;
use nject::{module, provider};
struct D<const I: usize>(u32);
#[module]
""" + "\n".join(exports) + """
struct Values([u64; COUNT]);
const COUNT: usize = """ + str(count) + """;
#[provider]
#[provide(u32, 1)]
struct App(#[import] Values);
fn main() {""" + body + "}\n"


def measure(root, args):
    library = args.library.resolve()
    (root / "Cargo.toml").write_text(f'''[package]
name = "scale"
version = "0.0.0"
edition = "2024"
[dependencies]
nject = {{ path = "{library}" }}
[profile.release]
incremental = false
''')
    (root / "src").mkdir()
    source = root / "src/main.rs"
    build = ["cargo", "+nightly", "build", "--release", "--quiet"]
    source.write_text("use nject as _; fn main() {}")
    subprocess.run(build, cwd=root, check=True)  # warm dependencies
    binary = root / "target/release/scale"
    for count in args.counts:
        timings = []
        for run in range(args.runs):
            source.write_text(f"// {run}\n" + fixture(count, args.case))
            start = time.monotonic()
            subprocess.run(build, cwd=root, check=True)
            timings.append(time.monotonic() - start)
        result = subprocess.check_output([binary], text=True)
        print(f"{count:4} build={statistics.median(timings):.3f}s size={binary.stat().st_size}{result}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library", type=Path, default=Path(__file__).resolve().parents[2] / "nject")
    parser.add_argument("--counts", type=int, nargs="+", default=[1, 10, 100, 1000])
    parser.add_argument("--case", choices=["iterate", "factories"], default="iterate")
    parser.add_argument("--runs", type=int, default=3)
    with tempfile.TemporaryDirectory() as temp:
        measure(Path(temp), parser.parse_args())
