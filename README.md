# Lyrical

Live lyrics and visuals for DJ sets.

[![App checks](https://github.com/DavidNiessen/lyrical/actions/workflows/app.yml/badge.svg)](https://github.com/DavidNiessen/lyrical/actions/workflows/app.yml)
[![MIT license](https://img.shields.io/badge/license-MIT-informational)](LICENSE)

[Website](https://davidniessen.github.io/lyrical/) · [Docs](https://davidniessen.github.io/lyrical/docs/) · [Download](https://davidniessen.github.io/lyrical/download/)

![Large lyrics that fill with light, over a blurred orange background](website/public/social.png)

Lyrical is a desktop app for DJs. It listens to your mix, recognises the track from your own library and puts the lyrics on a second screen, moving with the vocals.

- **Works from sound.** It is designed for any DJ software, controller or player, because it follows your mix and not a particular program.
- **Knows your remixes.** When no public lyrics exist, a speech model on your computer writes them down from the vocals and times them.
- **Colours from the cover.** The background is made from each track's artwork and moves gently with the music.
- **Mixes along.** During a transition, colours and lyrics move over to the next track.
- **Leaves your music alone.** Your library is indexed once, on your computer, and the files are only read.

> [!NOTE]
> The first version is still in development. Releases will show up on the [download page](https://davidniessen.github.io/lyrical/download/).

## Development

You need Node.js 24, stable Rust and the [system packages for Tauri](https://tauri.app/start/prerequisites/). [Build from source](https://davidniessen.github.io/lyrical/docs/build-from-source/) lists what macOS and Linux need on top.

```sh
git clone https://github.com/DavidNiessen/lyrical.git
cd lyrical
npm ci
npm run tauri dev
```

[CONTRIBUTING.md](CONTRIBUTING.md) shows how the code fits together, which checks to run and how releases are made.

## Help and security

Questions and problems: see [SUPPORT.md](SUPPORT.md). Please report vulnerabilities [privately](SECURITY.md).

## License

Lyrical is available under the [MIT license](LICENSE). Parts made by others are listed in [THIRD_PARTY.md](THIRD_PARTY.md).
