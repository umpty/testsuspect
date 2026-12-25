# Contributing

This project follows the [umpty handbook](https://github.com/umpty/handbook). Read `process.md` there before the first change.

```sh
make check
```

runs the lint, tests and audit of CI. `make fmt` formats. A change is ready when `make check` passes.

## Requirements

- Rust through [rustup](https://rustup.rs); the toolchain is pinned in `rust-toolchain.toml`
- make
- `make setup` installs the remaining tools

`make setup` also puts pytest, Jest, Vitest, Mocha, PHPUnit, Pest, RSpec and nextest into `target/runners`, in the versions that `tests/runners` pins. The tests run the real ones. A runner whose language is not on the machine is left out, and its tests print that. CI on Linux has all of them and fails without.

## Deviations

- There is no Windows build. A run is ended with everything it started, which rests on process groups and signals, and a command to show a failure is quoted for a Unix shell. Neither was built or tested for Windows. It works inside WSL.
