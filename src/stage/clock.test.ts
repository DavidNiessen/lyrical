import { expect, test } from 'vitest';
import { Clock } from './clock';

test('runs on between reports', () => {
  const clock = new Clock();
  clock.sync(10, 1.02, 0, 0);
  expect(clock.read(2)).toBeCloseTo(12.04);
});

test('spreads small corrections and never runs backwards', () => {
  const clock = new Clock();
  clock.sync(10, 1, 0, 0);
  // The report says the track is 60 ms behind.
  clock.sync(10.94, 1, 1, 1);
  let last = clock.read(1);
  expect(last).toBeCloseTo(11);
  for (let now = 1; now < 4; now += 1 / 60) {
    const position = clock.read(now);
    expect(position).toBeGreaterThanOrEqual(last);
    last = position;
  }
  expect(clock.read(5)).toBeCloseTo(14.94, 3);
});

test('follows a jump at once', () => {
  const clock = new Clock();
  clock.sync(10, 1, 0, 0);
  clock.sync(90, 1, 1, 1);
  expect(clock.read(1)).toBe(90);
});
