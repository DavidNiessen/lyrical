import { expect, test } from 'vitest';
import type { Line } from '../shared/types';
import { Sheet, Sweep } from './sheet';

function line(start: number, end: number, hidden = false): Line {
  const middle = (start + end) / 2;
  const word = (from: number, to: number) => ({ text: 'la', start: from, end: to, confidence: 1 });
  return { words: [word(start, middle), word(middle, end)], origin: 'heard', confidence: 1, hidden };
}
const sheet = (...lines: Line[]) => new Sheet({ language: 'en', reference: null, lines });

test('leaves out hidden lines', () => {
  expect(sheet(line(1, 2), line(3, 4, true)).lines).toHaveLength(1);
  expect(new Sheet(null).isVoiced(3)).toBe(false);
});

test('moves on shortly before the next line starts', () => {
  const lyrics = sheet(line(10, 12), line(13, 15));
  expect(lyrics.current(0)).toBe(0);
  expect(lyrics.current(12.5)).toBe(0);
  expect(lyrics.current(12.7)).toBe(1);
});

test('stays on a line until it is over when the next follows directly', () => {
  const lyrics = sheet(line(10, 12), line(12.1, 14));
  expect(lyrics.current(11.95)).toBe(0);
  expect(lyrics.current(12.05)).toBe(1);
});

test('leaves the stage during long breaks', () => {
  const lyrics = sheet(line(10, 12), line(40, 42));
  expect(lyrics.isVoiced(2)).toBe(false);
  expect(lyrics.isVoiced(8)).toBe(true);
  expect(lyrics.isVoiced(12.5)).toBe(true);
  expect(lyrics.isVoiced(25)).toBe(false);
  expect(lyrics.isVoiced(38)).toBe(true);
  expect(lyrics.isVoiced(50)).toBe(false);
});

test('knows when a line ends', () => {
  const lyrics = sheet(line(10, 12));
  expect(lyrics.untilBreak(11)).toBeCloseTo(1);
  expect(lyrics.untilBreak(9)).toBe(0);
  expect(lyrics.untilBreak(13)).toBe(0);
});

test('light moves steadily and reaches every word in time', () => {
  const words = line(1, 2).words;
  const sweep = new Sweep(words, [
    { left: 0, right: 90 },
    { left: 100, right: 300 },
  ]);
  expect(sweep.read(0)).toBe(0);
  expect(sweep.read(1.5)).toBeCloseTo(90);
  expect(sweep.read(9)).toBe(300);
  let last = 0;
  for (let time = 1; time <= 2; time += 0.01) {
    const place = sweep.read(time);
    expect(place).toBeGreaterThanOrEqual(last);
    expect(place - last).toBeLessThan(15);
    last = place;
  }
});

test('light waits while the singer rests inside a line', () => {
  const word = (start: number, end: number) => ({ text: 'la', start, end, confidence: 1 });
  const sweep = new Sweep(
    [word(1, 1.4), word(3, 3.4)],
    [
      { left: 0, right: 90 },
      { left: 100, right: 200 },
    ],
  );
  const before = sweep.read(1.4);
  expect(sweep.read(2.9) - before).toBeLessThanOrEqual(10);
});
