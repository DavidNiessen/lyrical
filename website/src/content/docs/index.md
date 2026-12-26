---
title: How Lyrical works
description: What happens between the track you play and the words on the screen.
order: 1
---

Lyrical has two jobs. Before the gig it gets to know your music. During the set it listens, finds out what is playing and shows the matching words and colours.

The first version is still in development. These pages describe how it is designed and grow along with the app.

## Before the gig: indexing

You choose the folder your music is in, and Lyrical goes through it once on your own computer. Your music files are only read, never changed.

For every track it collects three things:

- **A way to recognise it.** Lyrical remembers what the audio sounds like, not just what the file is called.
- **The lyrics and their timing.** It first asks a public lyrics database. For remixes, bootlegs and edits that nobody has written down, a speech model on your computer listens to the vocals.
- **The colours.** They come from the cover art. A track without a cover gets fallback colours.

## During the set: listening

Lyrical listens to the sound of your mix and compares it with your indexed library. That tells it which track is playing and where in the track you are.

Because it works from sound, it doesn't need a connection to your DJ software. It is designed to work with any program, controller or standalone player whose output can reach the computer.

## On the screen

The current line fills smoothly from left to right in time with the vocals, with the next lines waiting below. Behind it the colours of the cover move slowly and respond gently to the music.

When you mix into another track, the picture moves over to the new colours and lyrics with you.
