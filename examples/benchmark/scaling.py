"""Measure downstream compile time, executable size and iteration, and the compile time of
publishing events. Run with Python 3."""

import argparse
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

# The cases publishing events, whose count is the number of subscribers.
MESSAGING = ["publish", "publish-async", "fan-out"]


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


def messaging(count, case):
    """`count` subscribers, five for each event, spread over modules of twenty, so that each
    module has subscribers of several events. Every event is published once: `publish` runs sync
    subscribers with `now()`, `publish-async` awaits async ones, and `fan-out` calls the same
    subscribers as `&dyn` exports, with `iter()`, without the `messaging` feature."""
    events, modules = -(-count // 5), -(-count // 20)
    listed = [[] for _ in range(modules)]
    for i in range(count):
        listed[i % modules].append(i)
    items = [f"struct E{e}(u64);" for e in range(events)]
    if case == "fan-out":
        items.append("trait Subscriber<E> { fn handle(&self, event: &E, counter: &Counter); }")
        for i in range(count):
            items.append(f"struct S{i};\nimpl Subscriber<E{i // 5}> for S{i} {{ "
                         f"fn handle(&self, event: &E{i // 5}, counter: &Counter) {{ counter.add(event.0 + {i}); }} }}")
        for m, subscribers in enumerate(listed):
            exports = "\n".join(f"#[export(&'prov dyn Subscriber<E{i // 5}>, &S{i})]" for i in subscribers)
            items.append(f"#[module]\n{exports}\nstruct M{m};")
        items.append("fn fan<'p, E: 'p>(app: &'p App, event: &E) where App: Iterable<'p, &'p dyn Subscriber<E>> "
                     "{ for subscriber in app.iter() { subscriber.handle(event, &app.0); } }")
        publishes = [f"fan(app, &E{e}(black_box(1)));" for e in range(events)]
        uses = ["use nject::{Iterable, module, provider};"]
    else:
        asyncness = "async " if case == "publish-async" else ""
        for i in range(count):
            items.append(f"#[subscriber]\n{asyncness}fn on{i}(event: &E{i // 5}, counter: &Counter) "
                         f"{{ counter.add(event.0 + {i}); }}")
        for m, subscribers in enumerate(listed):
            names = ", ".join(f"on{i}" for i in subscribers)
            items.append(f"#[module]\n#[subscribe({names})]\nstruct M{m};")
        uses = ["use nject::{module, provider, subscriber};"]
        if case == "publish":
            publishes = [f"app.publish(&E{e}(black_box(1))).now();" for e in range(events)]
        else:
            # The subscribers never wait: one poll runs them.
            uses += ["use std::pin::pin;", "use std::task::{Context, Waker};"]
            publishes = ["let mut context = Context::from_waker(Waker::noop());"] + [
                f"let _ = pin!(app.publish(&E{e}(black_box(1)))).poll(&mut context);" for e in range(events)
            ]
    imports = ", ".join(f"#[import] M{m}" for m in range(modules))
    values = ", ".join(f"M{m}" for m in range(modules))
    return """#![allow(dead_code)]
use std::cell::Cell;
use std::hint::black_box;
""" + "\n".join(uses) + """
#[derive(Default)]
struct Counter(Cell<u64>);
impl Counter {
    fn add(&self, value: u64) { self.0.set(self.0.get() + value); }
}
""" + "\n".join(items) + f"""
#[provider]
struct App(#[provide] Counter, {imports});
fn main() {{
    let app = App(Counter::default(), {values});
    let app = black_box(&app);
    """ + "\n    ".join(publishes) + "\n}\n"


def measure(root, args):
    library = args.library.resolve()
    features = '"messaging"' if args.case in ["publish", "publish-async"] else ""
    (root / "Cargo.toml").write_text(f'''[package]
name = "scale"
version = "0.0.0"
edition = "2024"
[dependencies]
nject = {{ path = "{library}", features = [{features}] }}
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
            code = messaging(count, args.case) if args.case in MESSAGING else fixture(count, args.case)
            source.write_text(f"// {run}\n" + code)
            start = time.monotonic()
            subprocess.run(build, cwd=root, check=True)
            timings.append(time.monotonic() - start)
        result = subprocess.check_output([binary], text=True)
        print(f"{count:4} build={statistics.median(timings):.3f}s size={binary.stat().st_size}{result}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library", type=Path, default=Path(__file__).resolve().parents[2] / "nject")
    parser.add_argument("--counts", type=int, nargs="+", default=[1, 10, 100, 1000])
    parser.add_argument("--case", choices=["iterate", "factories"] + MESSAGING, default="iterate")
    parser.add_argument("--runs", type=int, default=3)
    with tempfile.TemporaryDirectory() as temp:
        measure(Path(temp), parser.parse_args())
