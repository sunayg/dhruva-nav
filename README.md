<p align="center"><img src="assets/logo/dhruva-icon-day.svg" width="112" alt="Dhruva logo: the Pole Star with the two pointer stars"></p>

# Dhruva

Dhruva is a new open-source marine chart plotter for sailors in general: a public project meant to do what OpenCPN does, not a tool fitted to its author's own charts or waters. Dhruva is Sanskrit for the pole star, the oldest reference sailors steered by. The engine is written in Rust and the app in Flutter, with Linux desktop and Android tablets as the first targets.

## Build

Install Rust with [rustup](https://rustup.rs); `rust-toolchain.toml` selects stable and the Android targets.

```
cargo build --workspace
cargo test --workspace
cargo fmt --check
cargo clippy --workspace -- -D warnings
```

The Flutter app (`app/`) is added in a later stage.

## Licence

GPL-3.0-or-later. See `LICENSE`.
