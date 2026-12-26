---
title: Prepare your library
description: Index your music and get the lyrics ready before the gig.
order: 2
---

Do this at home and leave plenty of time. Writing lyrics for a big collection can take many hours.

## Check your computer

- **Windows:** a 64-bit PC.
- **macOS:** a Mac with Apple silicon and macOS 14.6 or newer.
- **Linux:** a 64-bit PC with glibc 2.38 or newer, such as Ubuntu 24.04 or Debian 13. Run `ldd --version` to see yours. On an older system Lyrical doesn't start.

## Add your music

Open **Library** and add the folder your music is in. Lyrical reads FLAC, MP3, AAC and M4A, ALAC, WAV, AIFF and OGG files.

Lyrical looks for new, changed and removed files each time it starts, and only indexes what is new or changed. To check without a restart, open **Folders and lyrics** in the Library and choose **Look for new music**.

If you remove a folder, its lyrics are kept in case you add it again.

## Download the models

The first time, Lyrical asks before it downloads the models that write the lyrics. They need 2.3 GB and are downloaded only once. After that, writing lyrics happens on your own computer.

## Let it write

On a fast graphics card, expect about 40 to 100 seconds for each track. That makes 1,000 tracks an 11 to 28 hour job, so start early. Without the graphics card it is much slower.

Lyrical first learns how all your tracks sound, which is the quick part, and then writes the lyrics one track after the other. The line at the bottom shows how many tracks are done and about how long the rest takes. You can pause there, or close Lyrical and let it carry on the next time.

Tracks still waiting for their turn say **Lyrics to come**, and the filter with the same name lists them all.

### Get a track sooner

Open the track and press **Write lyrics**. It moves to the front, even before tracks that Lyrical hasn't learned yet. Do this for the music of your next set.

Lyrical stops writing while a set is running and leaves the computer to your show. **Wait during a set** under **Folders and lyrics** controls this.

## Look over the results

Tracks with lines that Lyrical isn't sure about are collected under **To check**. Those lines stay hidden until you decide. See [Correct the lyrics](/docs/correct-lyrics/) for how to fix them.

Very chopped or unclear vocals stay without text. Lyrical shows no words there rather than wrong ones.
