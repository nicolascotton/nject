# Benchmark
## Run
To run the benchmarks, use the following command on `nightly`:
```sh
cargo bench
```
baseline = The performance we want to achieve.

## Scaling and lazy resolution

Run `cargo bench -p perf --lib -- lazy::` to compare first and cached resolutions with
an equivalent handwritten `OnceCell` provider and measure scope creation.

From the workspace root, run:

```sh
python3 examples/benchmark/scaling.py
python3 examples/benchmark/scaling.py --case factories --counts 16 64 128
```

The script builds a temporary release-mode consumer of the local library. It warms the
dependencies, then reports the median downstream build time, executable size in bytes,
and median time per complete forward sum, reverse sum, partial sum (after consuming
both ends), `for` loop, and indexed access. Inputs come from a `black_box` array. The `factories`
case compiles a module of distinct outputs, with one dependency per factory. The `publish`,
`publish-async` and `fan-out` cases publish events (see [compile time](#compile-time)). Use
`--library /path/to/other/checkout/nject` to compare revisions on the same machine.

## Messaging

Run `cargo bench -p perf --lib messaging` to compare `send` and `publish` (the `messaging`
feature) with calling the same functions by hand, with the same dependencies. The handlers and
subscribers are never inlined, so that every bench calls them the same way: the difference is what
nject adds around the calls. Each bench runs `ITERATION_COUNT` (10,000) operations; a publish runs
ten subscribers, in two modules beside subscribers of another event.

From the workspace root, run `python3 examples/benchmark/asm.py` to compare their assembly: it
builds the library with `--emit asm`, and reports whether each nject function compiles to the same
machine code as its handwritten twin (the compiler then merges them), or their instruction counts
and calls. Add `--show NAME` to print a function.

On an Apple M-series machine, with the nightly of `rust-toolchain.toml` (2026-11):

| Operation | nject | By hand | Assembly |
| --- | ---: | ---: | --- |
| `send`, sync handler | 8.3 µs | 8.3 µs | Identical |
| `send`, async handler | 31.6 µs | 31.7 µs | Identical |
| `send` on a new scope, sending again | 41.5 µs | 40.3 µs | 15 and 14 instructions |
| `publish(..).now()`, sync subscribers | 68.5 µs | 67.3 µs | Identical |
| `publish(..).now()`, fallible subscribers | 66.2 µs | 66.8 µs | 74 and 75 instructions, same calls |
| `publish(..).await`, async subscribers | 179.7 µs | 181.9 µs | 52 and 60 instructions, same calls |
| Without `messaging`: iterating over `&dyn` exports | 60.7 µs | | Ten direct calls |

These are the means of three runs. Functions compiled to identical machine code differ by up to 2%,
with where each bench's code is: smaller differences are noise. The benches keep their apps on the
heap: on the stack, next to the frames of the operations, the subscribers' counter made timings
vary by a few percent with the layout of each frame.

An awaited publish runs like an `async` block awaiting each subscriber in turn: it keeps its step in
a register while it runs, and the future of the subscriber running in storage that all of them
share. The handler of the nested `send` takes the scope, through which it reads the provider: one
load more than its handwritten version, which takes the provider itself.

### Compile time

Publishing finds the subscribers of an event at compile time, so each event published costs build
time. From the workspace root, measure it with `scaling.py` (see above):

```sh
python3 examples/benchmark/scaling.py --case publish --counts 50 200 400 800
```

The count is the number of subscribers, five for each event, in modules of twenty, and every event
is published once. `publish` runs sync subscribers with `now()`, `publish-async` awaits async ones,
and `fan-out` runs the same subscribers without `messaging`: modules export them as `&dyn` trait
objects, which `iter()` gives. Median release build times, on the machine above:

| Subscribers (events) | `publish` | `publish-async` | `fan-out` |
| --- | ---: | ---: | ---: |
| 50 (10) | 0.30 s | 0.51 s | 0.25 s |
| 200 (40) | 1.26 s | 2.43 s | 1.56 s |
| 400 (80) | 2.78 s | 5.19 s | 5.75 s |
| 800 (160) | 6.87 s | 12.14 s | 23.67 s |

Before the subscribers that a module lists became one `Group` in the lists of providers, 800
subscribers took 29.6 s with `publish`, and 66.8 s with `publish-async`: compare revisions with
`--library`.

## Output
```
// BASELINE
test baseline::by_ref                    ... bench:       8,852.08 ns/iter (+/- 418.61)
test baseline::by_ref_dyn                ... bench:      22,922.69 ns/iter (+/- 648.13)
test baseline::by_ref_dyn_from_multiple  ... bench:      22,955.19 ns/iter (+/- 810.51)
test baseline::by_ref_from_scope_root    ... bench:       8,845.89 ns/iter (+/- 250.58)
test baseline::by_value                  ... bench:     146,553.94 ns/iter (+/- 4,645.51)
test baseline::by_value_from_multiple    ... bench:       3,441.07 ns/iter (+/- 84.87)
test baseline::by_value_from_scope       ... bench:     158,245.83 ns/iter (+/- 15,895.32)
test baseline::iter_by_dyn_ref           ... bench:      17,828.40 ns/iter (+/- 586.42)
test baseline::iter_by_value             ... bench:      14,787.33 ns/iter (+/- 448.53)
// NJECT
test module::by_ref_dyn_from_module      ... bench:      22,988.28 ns/iter (+/- 621.32)
test module::by_ref_from_module          ... bench:       8,841.79 ns/iter (+/- 390.06)
test module::iter_by_dyn_ref_from_module ... bench:      14,204.41 ns/iter (+/- 427.38)
test module::iter_by_value_from_module   ... bench:      12,746.64 ns/iter (+/- 1,269.88)
test provide::by_ref                     ... bench:       8,816.09 ns/iter (+/- 363.63)
test provide::by_ref_dyn                 ... bench:      22,920.67 ns/iter (+/- 679.69)
test provide::by_ref_dyn_from_multiple   ... bench:      22,996.42 ns/iter (+/- 653.87)
test provide::by_value                   ... bench:     146,225.74 ns/iter (+/- 8,960.14)
test provide::by_value_from_multiple     ... bench:       3,447.66 ns/iter (+/- 92.89)
test scope::by_ref_dyn_from_multiple     ... bench:      22,923.41 ns/iter (+/- 608.26)
test scope::by_ref_from_root             ... bench:       8,812.58 ns/iter (+/- 325.13)
test scope::by_value_from_multiple       ... bench:       3,463.38 ns/iter (+/- 352.57)
test scope::by_value_from_scope          ... bench:     155,942.45 ns/iter (+/- 4,979.98)
test scope::iter_by_dyn_ref_from_scope   ... bench:      14,415.17 ns/iter (+/- 348.49)
test scope::iter_by_value_from_scope     ... bench:      12,629.47 ns/iter (+/- 1,380.76)
```
