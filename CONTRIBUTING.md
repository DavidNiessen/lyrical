# Contributing to Lyrical

Thanks for helping. Bug reports from real sets, tests on gear we don't own and code are all welcome.

## Before you start

- **Bugs and ideas:** [open an issue](https://github.com/DavidNiessen/lyrical/issues/new/choose) first. For a small fix you can go straight to a pull request.
- **Security problems:** report them [privately](SECURITY.md), not as an issue.
- **Music:** never attach or commit copyrighted songs or lyrics. Use your own recordings, generated audio or music with a licence that allows it.

## How the code fits together

| Folder | What is in it |
| --- | --- |
| `src/` | The interface and the stage, in TypeScript, React and WebGL |
| `src-tauri/` | The desktop shell, built with Tauri |
| `crates/core/` | Indexing, recognition and lyrics, in Rust |
| `crates/cli/` | A command line tool around the core |
| `website/` | The landing page, docs and download page, in Astro |
| `.github/` | Checks, releases and issue forms |

## The app

You need Node.js 24, stable Rust and the [system packages for Tauri](https://tauri.app/start/prerequisites/). [Build from source](https://lyrical.niessen.dev/docs/build-from-source/) lists what macOS and Linux need on top.

```sh
npm ci
npm run tauri dev
```

To work on the interface alone, run `npm run dev` and open the address it prints. In a browser the app shows a made-up library, so you don't need Rust or music.

To try recognition without DJ gear, the command line tool writes a short mix of two files. `cargo run --release -p lyrical-cli -- help` lists everything it can do.

Run these before you open a pull request. They are the checks that run on GitHub:

```sh
npm run check
npm run build
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## The website

The website is a separate package with its own dependencies.

```sh
cd website
npm ci
npm run dev
```

Checks:

```sh
npm run check
npm run build
npm run check:links
npm run check:clicks
```

The last one clicks through the built site in Chrome and fails when something covers a link. Set `CHROME_PATH` to use another Chromium.

- Docs are Markdown files in `website/src/content/docs`. The `order` at the top of a file sets its place in the sidebar.
- The sleeves on the landing page are drawn in `website/art`. After changing one, run `node scripts/render-covers.mjs`, which needs Playwright.
- Every animation has to stop with the pause button and stay still for people who ask their system for reduced motion.

## Commits and pull requests

Commits follow [Conventional Commits](https://www.conventionalcommits.org/), because the version number and the release notes are made from them:

```
feat: follow pitch changes while a track plays
fix: keep lyrics in time after jumping to a cue point
docs: explain how to connect a mixer
```

Use `feat` and `fix` for what a user notices. Mark a breaking change with `!`, such as `feat!: …`. Changes that only touch `website/` or `.github/` don't start a release.

In the pull request, say what changes and how you checked it. Add a screenshot or a short video when something looks different.

## Releases

[release-please](https://github.com/googleapis/release-please) keeps a pull request open with the next version and its notes. When the maintainer merges it:

1. The version is tagged and a hidden draft release is made.
2. Installers for Windows, macOS and Linux are built and attached to it.
3. The release is published with checksums, and the download page is updated.

If a build fails, the release stays hidden. Run the failed jobs again from the Actions tab.

## License

By contributing you agree that your work is available under the [MIT license](LICENSE), like the rest of Lyrical.
