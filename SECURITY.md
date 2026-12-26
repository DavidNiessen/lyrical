# Security

## Reporting a vulnerability

Please don't report security problems in public issues. [Report them privately on GitHub](https://github.com/DavidNiessen/lyrical/security/advisories/new) instead. Describe what you found, how to reproduce it and what it lets an attacker do. You'll get an answer as soon as possible, and credit in the release that fixes it if you want it.

## Supported versions

Only the newest release gets fixes.

## What matters most

- **Files from strangers.** DJs collect tracks from many places. A music file, its tags or its cover must never be able to run code or reach files outside the library.
- **Text from outside.** Lyrics from a public database, tags and file names are shown on screen. They must always be treated as text, never as HTML or commands.
- **Your library stays yours.** Lyrical only reads music files. Anything that changes, deletes or uploads them is a serious bug.
- **Downloads.** Speech models are fetched on first use. Swapping one for something else, or tampering with the release pipeline, is in scope.
