---
title: Build from source
description: Run the newest code on your own computer, or make your own installer.
order: 9
---

Lyrical is a [Tauri](https://tauri.app/) app. The desktop part is written in Rust and the interface in TypeScript.

## What you need

- [Node.js](https://nodejs.org/) 24
- [Rust](https://rustup.rs/) 1.92 or newer
- The [system packages Tauri needs](https://tauri.app/start/prerequisites/) for your operating system

Some systems need a little more:

- **macOS:** a Mac with Apple silicon, macOS 14.6 or newer and the Xcode command line tools. Install them with `xcode-select --install`.
- **Linux:** glibc 2.38 or newer, so Ubuntu 24.04 or newer, because the ready-made ONNX Runtime needs it. Also install the ALSA headers, which are called `libasound2-dev` on Debian and Ubuntu.

## Get the code

```sh
git clone https://github.com/DavidNiessen/lyrical.git
cd lyrical
npm ci
```

## Start the app

```sh
npm run tauri dev
```

The first start takes a while, because all Rust code is compiled. After that, changes to the interface show up right away.

## Make an installer

```sh
npm run tauri build
```

The finished installers are in `target/release/bundle`.

## Run the checks

These are the same checks that run on every pull request:

```sh
npm run check
npm run build
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

[The contributing guide](https://github.com/DavidNiessen/lyrical/blob/master/CONTRIBUTING.md) explains how the code fits together and how to send a change.
