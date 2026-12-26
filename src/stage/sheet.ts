import type { Lyrics, Word } from '../shared/types';

export interface SheetLine {
  words: Word[];
  start: number;
  end: number;
  /** When the line moves to the centre. */
  cue: number;
}

/** Silence after which the lyrics leave the stage. */
const REST = 7;
const LINGER = 1.4;
const RETURN = 2.8;

/** The lines the audience may see, ready for quick lookups while playing. */
export class Sheet {
  readonly lines: SheetLine[];

  constructor(lyrics: Lyrics | null) {
    const shown = (lyrics?.lines ?? []).filter((line) => !line.hidden && line.words.length > 0);
    this.lines = shown.map((line, i) => {
      const start = line.words[0]!.start;
      const before = shown[i - 1]?.words.at(-1)!.end ?? -Infinity;
      // Move early when there is time, but never pull a line away mid-word.
      const cue = Math.max(start - 0.4, Math.min(before, start));
      return { words: line.words, start, end: line.words.at(-1)!.end, cue };
    });
  }

  /** Index of the line that belongs in the centre. */
  current(time: number): number {
    let low = 0;
    let high = this.lines.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (this.lines[middle]!.cue <= time) low = middle + 1;
      else high = middle;
    }
    return Math.max(low - 1, 0);
  }

  /** Whether lyrics belong on the stage, rather than the picture alone. */
  isVoiced(time: number): boolean {
    if (this.lines.length === 0) return false;
    const line = this.lines[this.current(time)]!;
    if (time < line.cue) return line.start - time < RETURN;
    const next = this.lines[this.current(time) + 1];
    const rest = (next?.start ?? Infinity) - line.end;
    if (rest <= REST) return true;
    return time < line.end + LINGER || (next !== undefined && next.start - time < RETURN);
  }

  /** Whether someone sings now or within the next seconds. */
  isSung(time: number, soon = 1.5): boolean {
    const i = this.current(time + soon);
    const line = this.lines[i];
    return line !== undefined && line.start < time + soon && line.end > time;
  }

  /** Seconds until the current line has been sung, 0 between lines. */
  untilBreak(time: number): number {
    const line = this.lines[this.current(time)];
    return line && line.start <= time ? Math.max(line.end - time, 0) : 0;
  }
}

/**
 * Where the light is at a given time. Goes through the start and end of every
 * word, without corners in between.
 */
export class Sweep {
  private readonly times: number[] = [];
  private readonly places: number[] = [];
  private readonly slopes: number[];

  constructor(words: Word[], edges: { left: number; right: number }[]) {
    words.forEach((word, i) => {
      const { left, right } = edges[i]!;
      const last = this.times.at(-1) ?? -Infinity;
      // Words that follow each other directly share one point.
      if (word.start > last + 0.12) this.add(word.start, left);
      this.add(Math.max(word.end, word.start + 0.04), right);
    });
    this.slopes = this.tangents();
  }

  private add(time: number, place: number): void {
    const last = this.times.at(-1) ?? -Infinity;
    if (time > last) {
      this.times.push(time);
      this.places.push(place);
    } else {
      this.places[this.places.length - 1] = place;
    }
  }

  /** Tangents that never overshoot (Fritsch and Carlson). */
  private tangents(): number[] {
    const { times, places } = this;
    const steps = times.slice(1).map((t, i) => (places[i + 1]! - places[i]!) / (t - times[i]!));
    const slopes = times.map((_, i) => {
      const before = steps[i - 1];
      const after = steps[i];
      if (before === undefined || after === undefined) return before ?? after ?? 0;
      return before * after <= 0 ? 0 : (2 * before * after) / (before + after);
    });
    return slopes;
  }

  read(time: number): number {
    const { times, places, slopes } = this;
    const last = times.length - 1;
    if (last < 0 || time <= times[0]!) return places[0] ?? 0;
    if (time >= times[last]!) return places[last]!;
    let i = 0;
    while (times[i + 1]! < time) i++;
    const width = times[i + 1]! - times[i]!;
    const x = (time - times[i]!) / width;
    const x2 = x * x;
    const x3 = x2 * x;
    return (
      places[i]! * (2 * x3 - 3 * x2 + 1) +
      slopes[i]! * width * (x3 - 2 * x2 + x) +
      places[i + 1]! * (3 * x2 - 2 * x3) +
      slopes[i + 1]! * width * (x3 - x2)
    );
  }
}
