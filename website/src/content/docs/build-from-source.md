---
title: Build from source
description: Run the newest code on your own computer, or make your own installer.
order: 9
---

Lyrical is a [Tauri](https://tauri.app/) app. The desktop part is written in Rust and the interface in TypeScript.

## What you need

- [Node.js](https://nodejs.org/) 24
- [Rust](https://rustup.rs/), the stable version
- The [system packages Tauri needs](https://tauri.app/start/prerequisites/) for your operating system

## Get the code

```sh
git clone https://github.com/DavidNiessen/lyrical.git
cd lyrical
npm ci
```

## Make an installer

```sh
npm run tauri build
```

The finished installers are in `target/release/bundle`.

## Run the checks

These are the same checks that run on every pull request:

```sh
npm run check
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

[The contributing guide](https://github.com/DavidNiessen/lyrical/blob/master/CONTRIBUTING.md) explains how the code fits together and how to send a change.
