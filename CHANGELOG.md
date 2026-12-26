# Changelog

## 0.1.0 (2026-12-26)


### New

* **cli:** measure recognition and inspect speech models ([1769af2](https://github.com/DavidNiessen/lyrical/commit/1769af2327f1a01fc690cd8d3c04652d126d4d85))
* **core:** decode, resample and time-stretch audio ([e1832bc](https://github.com/DavidNiessen/lyrical/commit/e1832bcf71b8943c521ee45751d9d6d6029cd761))
* **core:** index faster by reading every file once ([5473c41](https://github.com/DavidNiessen/lyrical/commit/5473c41a69f29fb2cfcf39d1c3b0e7a2d949d489))
* **core:** keep an indexed library and listen to a running set ([d3411b3](https://github.com/DavidNiessen/lyrical/commit/d3411b3815f9aa3ad68ce2d8aebea226741161f6))
* **core:** prepare lyrics from the audio and confirm published text ([819c15c](https://github.com/DavidNiessen/lyrical/commit/819c15c098c68da96fac74924409c3d0af7319c0))
* **core:** recognize filtered vocals from the song's own lines ([e12ee8f](https://github.com/DavidNiessen/lyrical/commit/e12ee8f8fdeb55fc52f2624b3184438862d14a66))
* **core:** recognize tracks and follow their position ([1713c07](https://github.com/DavidNiessen/lyrical/commit/1713c072236cab3c471781404708bf83fd618e07))
* **core:** separate, transcribe and align vocals locally ([43c2008](https://github.com/DavidNiessen/lyrical/commit/43c20085a9642f98422c70ed59dd29d57e9d9b78))
* give black and white covers more depth ([7ceb92b](https://github.com/DavidNiessen/lyrical/commit/7ceb92b1c3ba991e8280473313282db35038638c))
* say that file names can be sent when tags are missing ([92c81b7](https://github.com/DavidNiessen/lyrical/commit/92c81b7efbc97d97936fb4c058d4b9600ae11025))
* show live lyrics and colors on a stage window ([0523bad](https://github.com/DavidNiessen/lyrical/commit/0523badfe822eca30883e1e2fbbe12395fa137fa))
* show that a track waits for its lyrics ([646555e](https://github.com/DavidNiessen/lyrical/commit/646555e32a09ece575a161c893e06584b2fcb08c))
* show that lyrics are still to come and write asked tracks first ([b3af646](https://github.com/DavidNiessen/lyrical/commit/b3af646ec0cb79b72f7e24a449c2bffadc5d38df))


### Fixed

* **app:** seal the Mac app so that macOS accepts it after a download ([ece4ee0](https://github.com/DavidNiessen/lyrical/commit/ece4ee0e1550630a2bad961700ee20cf5f7cbec6))
* **core:** count only the tracks that will follow ([70e9f47](https://github.com/DavidNiessen/lyrical/commit/70e9f470a9982999650837d10a3ddf123e596a3b))
* **core:** write lyrics again after a rest ([cf7cd3b](https://github.com/DavidNiessen/lyrical/commit/cf7cd3b59a05cd7745689e80b60f5d1192f316cf))


### Faster

* **core:** learn more tracks at the same time when no set is running ([23f5cdc](https://github.com/DavidNiessen/lyrical/commit/23f5cdc9cc6e2b15d6cfd5bc35824d7afac23185))
* **core:** rule out noise before counting votes ([77bb48a](https://github.com/DavidNiessen/lyrical/commit/77bb48a9b4ca2248090b06c8aa11eb02f7a64225))
* draw no more frames than anyone can see ([0de80d0](https://github.com/DavidNiessen/lyrical/commit/0de80d05f0c044632fdede3b929f4bd5c3ad1ee0))
