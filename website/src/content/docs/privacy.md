---
title: What leaves your computer
description: Which data stays local, what is sent and how to turn it off.
order: 6
---

Your music never leaves your computer. Recognising tracks, separating the vocals and writing the lyrics all happen locally. Only a search for published lyrics sends something out, and you can turn it off.

## What is sent

Once you have turned on writing lyrics, Lyrical looks for published ones at [LRCLIB](https://lrclib.net/), a public lyrics database. For each track it sends:

- **The title and artist** from the file's tags. It also tries shorter forms, such as the title without "(Remix)" or only one of several artists.
- **The file name, if the title tag is missing.** Lyrical reads a name like `Title - Artist.mp3` as title and artist. Without a " - " the whole name, without its ending, is sent as the title.

So if a file has no title tag and its name says something private, rename it, add a title tag or turn the lookup off.

Audio, folder paths and account data are never sent.

The lookup is on by default. To turn it off, open **Folders and lyrics** in the Library and clear **Compare with published lyrics**. Then all words come from the models on your computer.

## What is downloaded

The models are downloaded once, after you agree. As with any website, the lyrics database and the download server can see your IP address.

## What is stored

The index, lyrics and colours are kept in the app's local data folder. Your music files are only read.
