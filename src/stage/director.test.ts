import { expect, test } from 'vitest';
import type { Deck, Line } from '../shared/types';
import { Director } from './director';
import { Sheet } from './sheet';

/** One line per two seconds, sung for `length` seconds each. */
function sheet(from: number, to: number, length = 1.8): Sheet {
  const lines: Line[] = [];
  for (let start = from; start < to; start += 2) {
    const words = [{ text: 'la', start, end: start + length, confidence: 1 }];
    lines.push({ words, origin: 'heard', confidence: 1, hidden: false });
  }
  return new Sheet({ language: 'en', reference: null, lines });
}

const deck = (track: number, position: number, presence: number, bass = presence): Deck => ({
  track,
  run: track,
  position,
  rate: 1,
  presence,
  bass,
  confidence: 1,
});

/** Plays a mix and calls `watch` for every frame. */
function play(
  director: Director,
  from: number,
  to: number,
  mix: (now: number) => Deck[],
  watch: (now: number) => void = () => {},
): void {
  let next = from;
  for (let now = from; now < to; now += 1 / 60) {
    if (now >= next) {
      director.report(mix(now), now, now);
      next += 0.232;
    }
    director.update(now, 0);
    watch(now);
  }
}

test('the first track takes the stage at once', () => {
  const director = new Director(() => sheet(0, 100));
  play(director, 0, 0.1, () => [deck(1, 5, 1)]);
  expect(director.focus).toBe(1);
  expect(director.parts.get(1)!.weight).toBe(1);
});

test('the picture follows the faders without steps', () => {
  const director = new Director(() => sheet(0, 100));
  let last = 0;
  play(
    director,
    0,
    20,
    (now) => {
      const x = Math.min(now / 10, 1);
      return [deck(1, now, 1 - x), deck(2, now, x)].filter((d) => d.presence > 0);
    },
    () => {
      const weights = [...director.parts.values()].map((part) => part.weight);
      expect(weights.reduce((sum, weight) => sum + weight, 0)).toBeCloseTo(1);
      const incoming = director.parts.get(2)?.weight ?? 0;
      expect(Math.abs(incoming - last)).toBeLessThan(0.02);
      last = incoming;
    },
  );
  expect(last).toBeGreaterThan(0.98);
});

test('lyrics change hands once, and between two lines', () => {
  const sheets = new Map([
    [1, sheet(0, 200)],
    [2, sheet(1, 200)],
  ]);
  const director = new Director((track) => sheets.get(track));
  const changes: number[] = [];
  let focus: number | null = 1;
  play(
    director,
    0,
    30,
    (now) => {
      const x = Math.min(Math.max((now - 5) / 16, 0), 1);
      return [deck(1, now, 1 - x), deck(2, now, x)].filter((d) => d.presence > 0.02);
    },
    (now) => {
      if (director.focus !== focus) changes.push(now);
      focus = director.focus;
    },
  );
  expect(focus).toBe(2);
  expect(changes).toHaveLength(1);
  expect(sheets.get(1)!.untilBreak(changes[0]!)).toBeLessThan(0.1);
});

test('an instrumental blend leaves the stage to the singer', () => {
  const sheets = new Map([
    [1, sheet(0, 200)],
    [2, new Sheet(null)],
  ]);
  const director = new Director((track) => sheets.get(track));
  play(director, 0, 10, (now) => [deck(1, now, 0.45), deck(2, now, 0.55)]);
  expect(director.focus).toBe(1);
});

test('lyrics leave when the track is gone, the picture stays', () => {
  const director = new Director(() => sheet(0, 100));
  play(director, 0, 5, (now) => [deck(1, now, 1)]);
  play(director, 5, 9, () => []);
  expect(director.focus).toBeNull();
  expect(director.parts.get(1)!.weight).toBe(1);
});
