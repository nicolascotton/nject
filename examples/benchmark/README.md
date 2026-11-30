# Benchmark
## Run
To run the benchmarks, use the following command on `nightly`:
```sh
cargo bench
```
baseline = The performance we want to achieve.
## Output
```
// BASELINE
test baseline::by_ref                    ... bench:       8,505.15 ns/iter (+/- 251.67)
test baseline::by_ref_dyn                ... bench:      21,829.17 ns/iter (+/- 404.64)
test baseline::by_ref_dyn_from_multiple  ... bench:      21,851.22 ns/iter (+/- 145.25)
test baseline::by_ref_from_scope_root    ... bench:       8,471.98 ns/iter (+/- 272.96)
test baseline::by_value                  ... bench:     139,720.83 ns/iter (+/- 2,184.22)
test baseline::by_value_from_multiple    ... bench:       3,279.10 ns/iter (+/- 51.89)
test baseline::by_value_from_scope       ... bench:     148,926.38 ns/iter (+/- 2,789.83)
test baseline::iter_by_dyn_ref           ... bench:      16,956.33 ns/iter (+/- 381.05)
test baseline::iter_by_value             ... bench:      14,060.57 ns/iter (+/- 275.84)
// NJECT
test module::by_ref_dyn_from_module      ... bench:      21,847.05 ns/iter (+/- 406.61)
test module::by_ref_from_module          ... bench:       8,471.56 ns/iter (+/- 275.06)
test module::iter_by_dyn_ref_from_module ... bench:      14,987.30 ns/iter (+/- 313.68)
test module::iter_by_value_from_module   ... bench:      12,021.96 ns/iter (+/- 211.21)
test provide::by_ref                     ... bench:       8,512.52 ns/iter (+/- 275.80)
test provide::by_ref_dyn                 ... bench:      21,862.89 ns/iter (+/- 332.27)
test provide::by_ref_dyn_from_multiple   ... bench:      21,887.10 ns/iter (+/- 387.35)
test provide::by_value                   ... bench:     139,786.91 ns/iter (+/- 2,074.47)
test provide::by_value_from_multiple     ... bench:       3,276.37 ns/iter (+/- 47.95)
test scope::by_ref_dyn_from_multiple     ... bench:      21,854.37 ns/iter (+/- 327.55)
test scope::by_ref_from_root             ... bench:       8,496.89 ns/iter (+/- 330.58)
test scope::by_value_from_multiple       ... bench:       3,276.69 ns/iter (+/- 57.62)
test scope::by_value_from_scope          ... bench:     148,318.07 ns/iter (+/- 2,538.83)
test scope::iter_by_dyn_ref_from_scope   ... bench:      15,266.55 ns/iter (+/- 793.69)
test scope::iter_by_value_from_scope     ... bench:      12,044.91 ns/iter (+/- 711.78)
```