# Fuzzing

Needs the nightly compiler and [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz). From the folder of the repository, for a minute:

```
cargo +nightly fuzz run diff fuzz/corpus/diff fuzz/seeds/diff -- -max_total_time=60
```

Targets: `address`, `browser`, `contents`, `diff`, `helper`, `log`, `names`, `refs`, `service`, `status`, `trust`. What is found goes to `corpus/` and `artifacts/`, which stay out of Git; `seeds/` is made up by hand. An input that
made a target fall becomes an ordinary test beside the parser.

Parsers that are private are reached through a module `fuzzing` in their crate, which is there only with `cfg(fuzzing)`; cargo-fuzz sets it. How each service's own
answers are read has no target: `crates/services/tests/bad_answers.rs` looks at those.
