import type { Rgb } from '../shared/types';
import { Sheet, Sweep } from './sheet';

/** Lines kept on the stage above and below the current one. */
const ABOVE = 2;
const BELOW = 6;
/** Where the current line sits, as a share of the height. */
const ANCHOR = 0.36;

interface Row {
  element: HTMLElement;
  words: HTMLElement[];
  top: number;
  height: number;
  /** Left edge of every word along the unwrapped line, in pixels. */
  lefts: number[];
  sweep: Sweep;
  /** Offset from the resting place, moved by a spring. */
  y: number;
  speed: number;
  on: boolean;
  lit: boolean | null;
}

/** The lyrics of one track. */
export class Layer {
  readonly element = document.createElement('div');
  private rows: Row[] = [];
  private index = -1;
  private shown = false;
  private width = 0;
  private height = 0;
  private em = 0;

  constructor(
    readonly sheet: Sheet,
    tint: Rgb,
  ) {
    this.element.className = 'layer';
    this.element.style.setProperty('--tint', tint.join(' '));
    for (const line of sheet.lines) {
      const element = document.createElement('p');
      const words = line.words.map((word, i) => {
        if (i > 0) element.append(' ');
        const span = document.createElement('span');
        span.textContent = word.text;
        element.append(span);
        return span;
      });
      this.element.append(element);
      this.rows.push({
        element,
        words,
        top: 0,
        height: 0,
        lefts: [],
        sweep: new Sweep([], []),
        y: 0,
        speed: 0,
        on: true,
        lit: null,
      });
    }
  }

  /** Measures all lines. Needed after a change of size or font. */
  measure(width: number, height: number): void {
    this.width = width;
    this.height = height;
    for (const row of this.rows) row.element.hidden = false;
    this.em = parseFloat(getComputedStyle(this.element).fontSize);
    const space = this.em * 0.26;
    let top = 0;
    // Read everything first, so the browser lays out only once.
    const sizes = this.rows.map((row) => ({
      height: row.element.offsetHeight,
      // The padding only makes room for tall letters.
      widths: row.words.map((word) => word.offsetWidth - this.em * 0.08),
    }));
    this.rows.forEach((row, i) => {
      const { height: tall, widths } = sizes[i]!;
      row.top = top;
      row.height = tall;
      top += tall + this.em * 0.42;
      let left = 0;
      row.lefts = widths.map((wide) => {
        const at = left;
        left += wide + space;
        return at;
      });
      row.sweep = new Sweep(
        this.sheet.lines[i]!.words,
        row.lefts.map((at, w) => ({ left: at, right: at + widths[w]! })),
      );
      row.on = true;
      row.lit = null;
    });
    this.index = -1;
  }

  /** Draws the moment `time`. `visible` says whether this layer has the stage. */
  draw(time: number, step: number, visible: boolean): void {
    const show = visible && this.sheet.isVoiced(time);
    if (show !== this.shown) {
      this.shown = show;
      this.element.classList.toggle('shown', show);
    }
    if (this.rows.length === 0 || this.width === 0) return;
    const index = this.sheet.current(time);
    const jumped = this.index < 0 || Math.abs(index - this.index) > 2;
    this.index = index;
    const base = this.rows[index]!.top;
    this.rows.forEach((row, i) => {
      const distance = i - index;
      const on = distance >= -ABOVE && distance <= BELOW;
      if (on !== row.on) {
        row.on = on;
        row.element.hidden = !on;
      }
      const target = row.top - base + this.height * ANCHOR;
      if (!on || jumped) {
        row.y = target;
        row.speed = 0;
      } else {
        // Lines further down follow a little later, like beads on a string.
        const stiffness = 90 / (1 + Math.max(distance, 0) * 0.22);
        const pull = stiffness * (target - row.y) - 2 * Math.sqrt(stiffness) * row.speed;
        row.speed += pull * step;
        row.y += row.speed * step;
      }
      if (!on) return;
      const { style } = row.element;
      style.transform = `translate3d(0, ${row.y.toFixed(2)}px, 0)`;
      row.element.dataset.distance = String(distance);
      this.light(row, i, time);
    });
  }

  private light(row: Row, i: number, time: number): void {
    const line = this.sheet.lines[i]!;
    // Lines that are done or still to come don't change from frame to frame.
    const settled = time < line.start - 0.7 ? false : time > line.end + 0.9 ? true : null;
    if (settled !== null && settled === row.lit) return;
    row.lit = settled;
    const soft = this.em * 0.55;
    const ending = Math.min(Math.max((time - line.end) / 0.35, 0), 1);
    const starting = Math.min(Math.max((line.start - time) / 0.25, 0), 1);
    const place = row.sweep.read(time) + (ending - starting) * soft;
    row.words.forEach((element, w) => {
      const word = line.words[w]!;
      const rise = Math.min(Math.max((time - word.start + 0.12) / 0.5, 0), 1);
      const lift = 1 - rise * rise * (3 - 2 * rise);
      element.style.setProperty('--x', `${(place - row.lefts[w]! + this.em * 0.04).toFixed(1)}px`);
      element.style.transform = lift === 0 ? '' : `translateY(${(lift * 0.055).toFixed(4)}em)`;
    });
  }

  remove(): void {
    this.element.remove();
  }
}
