---
title: How Lyrical works
description: What happens between the track you play and the words on the screen.
order: 1
---

Lyrical has two jobs. Before the gig it gets to know your music. During the set it listens, finds out what is playing and shows the matching words and colours.

## Before the gig: indexing

You choose the folder your music is in, and Lyrical goes through it once on your own computer. Your music files are only read, never changed.

For every track it collects three things:

- **A way to recognise it.** Lyrical remembers what the audio sounds like, not what the file is called.
- **The words and their timing.** Models on your computer separate the vocals, write down the words and note when each one is sung.
- **The colours.** They come from the cover art. A track without a cover gets fallback colours.

### Why published lyrics are checked first

For many songs the correct words are already online. But a tag can be wrong, and your file may be an extended version or an edit with half the verses missing.

So Lyrical compares published lyrics with the vocals in your file, and only uses the text where the two match. The timing always comes from your file.

## During the set: listening

Lyrical listens to your mix and compares it with your indexed library. That tells it which track is playing and where in the track you are.

Because it works from sound, it doesn't need a connection to your DJ software. It is designed to work with any program, controller or player whose sound can reach the computer. [Connect the sound](/lyrical/docs/connect-the-sound/) shows the ways to do that.

## On the screen

The current line fills smoothly from left to right in time with the vocals, with the next lines waiting below. Behind it the colours of the cover move slowly and respond gently to the music.

When you mix, the colours follow your faders the whole way through. The lyrics change to the next track between two lines, so nobody loses a line halfway.
