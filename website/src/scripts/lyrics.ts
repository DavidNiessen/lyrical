/** Plays a block of lyric lines: words fill with light as they are sung. */
interface Word {
  el: HTMLElement;
  from: number;
  to: number;
}

interface Line {
  el: HTMLElement;
  words: Word[];
  from: number;
  /** Offset and speed of the spring that moves the line, in pixels. */
  y: number;
  v: number;
}

/** Silence between two lines, and how early a line moves into place. */
const GAP = 0.55;
const LEAD = 0.28;

export class Lyrics {
  readonly length: number;
  time = 0;
  private lines: Line[] = [];
  private active = -1;
  private tops: number[] = [];
  private settled = false;

  constructor(root: HTMLElement) {
    let clock = 0.7;
    for (const el of root.querySelectorAll<HTMLElement>('[data-line]')) {
      const from = clock;
      const words = [...el.querySelectorAll<HTMLElement>('[data-beat]')].map((word) => {
        const start = clock;
        clock += Number(word.dataset.beat);
        return { el: word, from: start, to: clock };
      });
      this.lines.push({ el, words, from, y: 0, v: 0 });
      clock += GAP;
    }
    this.length = clock + 1.1;
    root.classList.add('is-live');
    const measure = () => {
      this.tops = this.lines.map((line) => line.el.offsetTop);
      this.settled = false;
      this.render(0);
    };
    measure();
    new ResizeObserver(measure).observe(root);
  }

  /** Moves on by `dt` seconds and starts over at the end. */
  play(dt: number): void {
    this.time += dt;
    if (this.time > this.length) this.time = 0;
    this.render(dt);
  }

  render(dt: number): void {
    const { time, lines } = this;
    let current = 0;
    lines.forEach((line, i) => {
      if (time >= line.from - LEAD) current = i;
    });
    if (current !== this.active) {
      this.active = current;
      lines.forEach(({ el, words }, i) => {
        el.dataset.state = i < current ? 'past' : i === current ? 'now' : 'next';
        el.style.setProperty('--away', String(Math.min(Math.abs(i - current), 4)));
        if (i !== current) for (const w of words) w.el.style.setProperty('--sung', i < current ? '1' : '0');
      });
    }

    const target = -(this.tops[current] ?? 0);
    const step = Math.min(dt, 0.032);
    lines.forEach((line, i) => {
      if (this.settled) {
        // Lines further down follow a little later, like a pulled chain.
        const stiffness = 95 / (1 + Math.max(0, i - current) * 0.32);
        line.v += ((target - line.y) * stiffness - line.v * 1.84 * Math.sqrt(stiffness)) * step;
        line.y += line.v * step;
      } else {
        line.y = target;
        line.v = 0;
      }
      line.el.style.transform = `translate3d(0, ${line.y.toFixed(2)}px, 0)`;
    });
    for (const word of lines[current]?.words ?? []) {
      const sung = Math.min(1, Math.max(0, (time - word.from) / (word.to - word.from)));
      word.el.style.setProperty('--sung', sung.toFixed(3));
    }
    this.settled = true;
  }
}
