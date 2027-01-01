# Fuzzing

Needs the nightly compiler and [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz). From the folder of the repository, for a minute:

```
cargo +nightly fuzz run diff fuzz/corpus/diff fuzz/seeds/diff -- -max_total_time=60
```

Targets: `diff`, `address`, `names`. What is found goes to `corpus/` and `artifacts/`, which stay out of Git; `seeds/` is made up by hand. An input that
made a target fall becomes an ordinary test beside the parser.

The parsers of `crates/git`, `crates/helper`, `crates/auth` and `crates/services` are private to their crates and have no target yet.
