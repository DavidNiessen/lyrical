import './stage.css';
import { api, on } from '../shared/api';
import type { Look, Track } from '../shared/types';
import { Director } from './director';
import { Layer } from './layer';
import { Picture, type Cover } from './picture';
import { Pulse } from './pulse';
import { Sheet } from './sheet';

/** Seconds a title stays, and how loud a track has to be to get one. */
const TITLE = 7;
const LEAD = 0.55;
/** Very fast displays skip frames, which saves power for the DJ software. */
const SHORTEST = 1 / 150;

const NIGHT = {
  colors: [
    [232, 100, 28],
    [111, 143, 214],
    [96, 34, 20],
    [26, 13, 10],
  ],
  text: [255, 227, 200],
} satisfies Track['palette'];

interface Act {
  track: Track;
  sheet: Sheet;
  layer: Layer;
  cover: Cover;
}

/**
 * Everything the audience sees. Fills its element, so the same stage runs on
 * the projector and as a preview in the control window.
 */
export class Stage {
  private readonly picture: Picture;
  private readonly lyrics = document.createElement('div');
  private readonly title = document.createElement('div');
  private readonly director: Director;
  private readonly pulse = new Pulse();
  private readonly acts = new Map<number, Act>();
  private readonly loading = new Set<number>();
  private readonly endings: (() => void)[] = [];
  private night: Cover | null = null;
  private nightShare = 1;
  private look: Look = { size: 1, light: 1, movement: 0.5, titles: true, ahead: 0 };
  private flow = 0;
  private open = 1;
  private last = 0;
  private frame = 0;
  private titled: number | null = null;
  private titleUntil = 0;

  constructor(private readonly root: HTMLElement) {
    const canvas = document.createElement('canvas');
    this.lyrics.className = 'lyrics';
    this.title.className = 'title';
    root.classList.add('stage');
    root.replaceChildren(canvas, this.lyrics, this.title);
    this.picture = new Picture(canvas);
    this.director = new Director((track) => this.acts.get(track)?.sheet);

    const size = new ResizeObserver(() => this.measure());
    size.observe(root);
    this.endings.push(
      () => size.disconnect(),
      on('look', (look) => this.setLook(look)),
      on('levels', (levels) => this.pulse.hear(levels, performance.now() / 1000)),
      on('decks', (report) => {
        const now = performance.now() / 1000;
        const age = Math.max(Date.now() - report.at, 0) / 1000;
        this.director.report(report.decks, now - age, now);
        for (const deck of report.decks) void this.prepare(deck.track);
      }),
      on('lyrics', (track) => void this.reload(track)),
      on('track', (track) => {
        const act = this.acts.get(track.id);
        if (act && act.track.lyrics !== track.lyrics) void this.reload(track.id);
      }),
    );
    void this.begin();
  }

  private async begin(): Promise<void> {
    const [overview, night] = await Promise.all([
      api.overview(),
      this.picture.load(null, NIGHT, 1),
      document.fonts.load('800 40px "Inter Variable"'),
    ]);
    this.night = night;
    this.setLook(overview.look);
    this.last = performance.now() / 1000;
    this.frame = requestAnimationFrame(this.draw);
  }

  private setLook(look: Look): void {
    const resized = look.size !== this.look.size;
    this.look = look;
    this.root.style.setProperty('--size', String(look.size));
    if (resized) this.measure();
  }

  private measure(): void {
    const { clientWidth, clientHeight } = this.root;
    this.picture.resize(clientWidth, clientHeight);
    for (const act of this.acts.values()) act.layer.measure(clientWidth, clientHeight);
  }

  /** Gets a track ready before it takes the stage. */
  private async prepare(id: number): Promise<void> {
    if (this.acts.has(id) || this.loading.has(id)) return;
    this.loading.add(id);
    try {
      const [track, lyrics, picture] = await Promise.all([api.track(id), api.lyrics(id), api.cover(id)]);
      if (!track) return;
      const cover = await this.picture.load(picture, track.palette, id);
      const sheet = new Sheet(lyrics);
      const layer = new Layer(sheet, track.palette.text);
      this.lyrics.append(layer.element);
      layer.measure(this.root.clientWidth, this.root.clientHeight);
      this.acts.set(id, { track, sheet, layer, cover });
    } finally {
      this.loading.delete(id);
    }
  }

  /** Swaps in lyrics that changed while their track is on the stage. */
  private async reload(id: number): Promise<void> {
    if (!this.acts.has(id)) return;
    const lyrics = await api.lyrics(id);
    const act = this.acts.get(id);
    if (!act) return;
    act.layer.remove();
    act.sheet = new Sheet(lyrics);
    act.layer = new Layer(act.sheet, act.track.palette.text);
    this.lyrics.append(act.layer.element);
    act.layer.measure(this.root.clientWidth, this.root.clientHeight);
  }

  private readonly draw = (stamp: number): void => {
    this.frame = requestAnimationFrame(this.draw);
    const now = stamp / 1000;
    if (now - this.last < SHORTEST) return;
    const step = Math.min(Math.max(now - this.last, 0), 0.05);
    this.last = now;
    const { director, look, pulse } = this;
    director.update(now, look.ahead);
    pulse.update(now, step);

    const parts = [...director.parts.values()].sort((a, b) => b.weight - a.weight);
    let singing = false;
    for (const part of parts) {
      const act = this.acts.get(part.track);
      if (!act) continue;
      const time = part.clock.read(now) + look.ahead;
      const focused = director.focus === part.track;
      act.layer.draw(time, step, focused);
      singing ||= focused && act.sheet.isVoiced(time);
    }
    for (const [id, act] of this.acts) {
      if (director.parts.has(id)) continue;
      act.layer.remove();
      this.picture.release(act.cover);
      this.acts.delete(id);
    }
    this.announce(parts[0]?.track, parts[0]?.weight ?? 0, now);

    this.open += ((singing ? 0 : 1) - this.open) * (1 - Math.exp(-step / 1.6));
    const known = parts.flatMap((part) => {
      const act = this.acts.get(part.track);
      return act ? [{ cover: act.cover, share: part.weight }] : [];
    });
    this.nightShare += ((known.length > 0 ? 0 : 1) - this.nightShare) * (1 - Math.exp(-step / 1.5));
    const covers = known.map(({ cover, share }) => ({ cover, share: share * (1 - this.nightShare) }));
    if (this.night && this.nightShare > 0.003) covers.push({ cover: this.night, share: this.nightShare });
    covers.sort((a, b) => b.share - a.share);
    const strength = look.movement * 2;
    this.flow += step * (0.55 + pulse.energy * strength * 0.9);
    this.picture.draw({
      covers,
      time: this.flow,
      pulse: pulse.value.map((v) => v * strength) as [number, number, number],
      light: look.light,
      open: this.open,
    });
  };

  /** Shows what is playing for a moment once a track leads the mix. */
  private announce(track: number | undefined, share: number, now: number): void {
    const act = track === undefined ? undefined : this.acts.get(track);
    if (act && track !== this.titled && share > LEAD) {
      this.titled = track!;
      this.titleUntil = now + TITLE;
      const name = document.createElement('strong');
      const artist = document.createElement('span');
      name.textContent = act.track.title;
      artist.textContent = act.track.artist;
      this.title.replaceChildren(name, artist);
      this.title.style.setProperty('--tint', act.track.palette.text.join(' '));
    }
    this.title.classList.toggle('shown', this.look.titles && now < this.titleUntil);
  }

  destroy(): void {
    cancelAnimationFrame(this.frame);
    for (const end of this.endings) end();
    this.picture.destroy();
    this.root.replaceChildren();
  }
}
