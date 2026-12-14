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
case compiles a module of distinct outputs, with one dependency per factory. Use
`--library /path/to/other/checkout/nject` to compare revisions on the same machine.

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
