import type { Deck } from '../shared/types';
import { Clock } from './clock';
import type { Sheet } from './sheet';

/** Seconds in which the picture follows the mixer. */
const FOLLOW = 1.3;
/** Seconds without any track until the lyrics leave. */
const HOLD = 2.5;
/** A challenger has to lead this long before the lyrics change hands. */
const PATIENCE = 0.8;
/** The longest wait for the end of a line. */
const POLITE = 3;
const FORGET = 12;

export interface Part {
  track: number;
  clock: Clock;
  /** Share of the picture, 0 to 1. All shares add up to 1. */
  weight: number;
  presence: number;
  bass: number;
  /** When the track was last reported. */
  seen: number;
  present: boolean;
}

/**
 * Decides what the audience sees while tracks are mixed. The picture follows
 * the faders all the time. The lyrics belong to one track at a time and change
 * hands between two lines.
 */
export class Director {
  readonly parts = new Map<number, Part>();
  /** Track whose lyrics are on the stage. */
  focus: number | null = null;
  private challenger: number | null = null;
  private since = 0;
  private last = 0;

  constructor(private readonly sheet: (track: number) => Sheet | undefined) {}

  /** Takes in a report. `at` and `now` are seconds of the same clock. */
  report(decks: Deck[], at: number, now: number): void {
    for (const part of this.parts.values()) part.present = false;
    // The same track may run on two decks. The louder one counts.
    const ordered = [...decks].sort((a, b) => a.presence - b.presence);
    for (const deck of ordered) {
      let part = this.parts.get(deck.track);
      if (!part) {
        part = {
          track: deck.track,
          clock: new Clock(),
          weight: 0,
          presence: 0,
          bass: 0,
          seen: now,
          present: true,
        };
        this.parts.set(deck.track, part);
      }
      part.clock.sync(deck.position, deck.rate, at, now);
      Object.assign(part, { presence: deck.presence, bass: deck.bass, seen: now, present: true });
    }
  }

  /** Moves everything on to `now`. */
  update(now: number, ahead: number): void {
    const step = Math.min(Math.max(now - this.last, 0), 0.25);
    this.last = now;
    this.balance(now, step);
    this.choose(now, ahead);
  }

  private balance(now: number, step: number): void {
    const parts = [...this.parts.values()];
    const share = (part: Part) => (part.present ? 0.02 + part.presence * 0.6 + part.bass * 0.4 : 0);
    const total = parts.reduce((sum, part) => sum + share(part), 0);
    // While nothing is recognised, the last picture stays.
    if (total > 0) {
      const pull = 1 - Math.exp(-step / FOLLOW);
      const first = parts.every((part) => part.weight === 0);
      for (const part of parts) {
        const target = share(part) / total;
        part.weight = first ? target : part.weight + (target - part.weight) * pull;
      }
      const sum = parts.reduce((all, part) => all + part.weight, 0);
      for (const part of parts) part.weight /= sum;
    }
    for (const part of parts) {
      if (!part.present && now - part.seen > FORGET && part.weight < 0.004) this.parts.delete(part.track);
    }
  }

  private choose(now: number, ahead: number): void {
    const time = (part: Part) => part.clock.read(now) + ahead;
    const claim = (part: Part): number => {
      const sheet = this.sheet(part.track);
      if (!part.present || !sheet) return 0;
      return part.presence * (sheet.isSung(time(part)) ? 1 : 0.4);
    };
    const holder = this.focus === null ? undefined : this.parts.get(this.focus);
    if (!holder || now - holder.seen > HOLD) this.focus = null;

    let best: Part | undefined;
    for (const part of this.parts.values()) {
      if (part.presence >= 0.22 && claim(part) > (best ? claim(best) : 0)) best = part;
    }
    if (!best || best.track === this.focus) {
      this.challenger = null;
      return;
    }
    if (this.focus === null || !holder) {
      this.focus = best.track;
      this.challenger = null;
      return;
    }
    if (claim(best) < claim(holder) * 1.25) {
      this.challenger = null;
      return;
    }
    if (this.challenger !== best.track) {
      this.challenger = best.track;
      this.since = now;
    }
    const waited = now - this.since;
    const midLine = (this.sheet(holder.track)?.untilBreak(time(holder)) ?? 0) > 0.05;
    const audible = holder.present && holder.presence > 0.15;
    if (waited >= PATIENCE && (!midLine || !audible || waited >= POLITE)) {
      this.focus = best.track;
      this.challenger = null;
    }
  }
}
