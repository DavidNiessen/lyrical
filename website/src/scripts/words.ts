/**
 * Turns a waveform into a sentence. The drawing starts as a full mix, loses
 * everything but the vocals, and then every bar breaks into the pieces of the
 * letters that sit in its column.
 */
interface Column {
  x: number;
  row: number;
  /** Height of the vocals and of everything else, 0 to 1. */
  voice: number;
  band: number;
  /** Top and bottom of each stroke of the letters in this column. */
  runs: [number, number][];
  /** Where the word starts and ends in singing order, 0 to 1. */
  order: number;
}

const clamp = (v: number) => Math.min(1, Math.max(0, v));
const ease = (v: number) => {
  const t = clamp(v);
  return t * t * (3 - 2 * t);
};
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

/** Repeatable noise, so the waveform is the same on every visit. */
const noise = (n: number) => {
  const s = Math.sin(n * 127.1 + 311.7) * 43758.5453;
  return s - Math.floor(s);
};

export class WaveWords {
  private columns: Column[] = [];
  private ctx: CanvasRenderingContext2D;
  private step = 4;
  private rowHeight = 0;
  private drawn = -1;
  private wide = 0;
  private rows: string[] = [];
  private rowStarts: number[] = [];
  private font = '';
  private baseline = 0;

  constructor(
    private canvas: HTMLCanvasElement,
    private text: string,
    private onResize: () => void,
  ) {
    this.ctx = canvas.getContext('2d')!;
    this.layout();
    new ResizeObserver(() => {
      if (canvas.clientWidth === this.wide) return;
      this.layout();
      this.onResize();
    }).observe(canvas);
  }

  /** Reads the letters again, for example once the font has loaded. */
  refresh(): void {
    this.layout();
  }

  private layout(): void {
    const { canvas, ctx } = this;
    const width = canvas.clientWidth;
    this.wide = width;
    this.drawn = -1;
    const family = getComputedStyle(canvas).fontFamily;
    const words = this.text.split(' ');
    const rowCount = width < 560 ? 3 : width < 900 ? 2 : 1;
    this.rows = splitRows(words, rowCount);

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.font = `800 100px ${family}`;
    const widest = Math.max(...this.rows.map((row) => ctx.measureText(row).width));
    const size = Math.min((width / widest) * 100, 150);
    this.font = `800 ${size}px ${family}`;
    this.rowHeight = size * (rowCount === 1 ? 2.6 : 1.7);
    this.baseline = this.rowHeight / 2 + size * 0.35;
    const height = this.rowHeight * this.rows.length;
    canvas.style.height = `${height}px`;
    const dpr = Math.min(devicePixelRatio, 2);
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);

    // Read the letters once, column by column.
    const page = document.createElement('canvas');
    page.width = Math.ceil(width);
    page.height = Math.ceil(height);
    const ink = page.getContext('2d', { willReadFrequently: true })!;
    ink.font = this.font;
    this.rows.forEach((row, r) => ink.fillText(row, 0, r * this.rowHeight + this.baseline));
    const pixels = ink.getImageData(0, 0, page.width, page.height);

    this.step = width < 560 ? 3 : 4;
    this.columns = [];
    this.rowStarts = [];
    const total = this.rows.length * width;
    this.rows.forEach((row, r) => {
      this.rowStarts.push((r * width) / total);
      const spans = wordSpans(ink, row);
      const top = Math.floor(r * this.rowHeight);
      const bottom = Math.min(page.height, Math.floor((r + 1) * this.rowHeight));
      for (let x = 0; x + this.step <= width; x += this.step) {
        const seed = r * 1000 + x;
        const span = spans.find(([from, to]) => x >= from - this.step && x < to);
        const along = span ? (x - span[0]) / (span[1] - span[0]) : 0;
        const voice = span ? (0.2 + 0.8 * Math.sin(Math.PI * clamp(along)) ** 0.7) * (0.45 + 0.55 * noise(seed)) : 0;
        const beat = Math.exp(-((x / 58) % 1) * 3.2);
        this.columns.push({
          x,
          row: r,
          voice: voice * 0.62,
          band: 0.28 + 0.44 * beat + 0.28 * noise(seed + 0.5),
          runs: strokes(pixels, x + this.step / 2, top, bottom),
          order: (r * width + x) / total,
        });
      }
    });
  }

  /** `t` goes from 0, the whole mix, to 1, the sung sentence. */
  draw(t: number, tint: string): void {
    if (Math.abs(t - this.drawn) < 0.0004) return;
    this.drawn = t;
    const { ctx, canvas, step, rowHeight } = this;
    const dpr = canvas.width / this.wide;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, this.wide, canvas.height);

    const split = ease(t / 0.32);
    const turn = clamp((t - 0.34) / 0.44);
    const sing = clamp((t - 0.82) / 0.18);
    const print = ease((turn - 0.86) / 0.14);

    for (const c of this.columns) {
      const mid = (c.row + 0.5) * rowHeight;
      // The words appear from left to right, in the order they are sung.
      const own = ease((turn * 1.55 - c.order * 0.55) / 1);

      const band = c.band * (1 - ease(split * 1.5 - (1 - c.order) * 0.5));
      if (band > 0.01) {
        ctx.globalAlpha = 0.3 * (1 - split * 0.5);
        ctx.fillStyle = tint;
        const h = band * rowHeight * 0.94;
        ctx.fillRect(c.x, mid - h / 2, step - 1.5, h);
      }

      const h = Math.max(c.voice * rowHeight, c.voice > 0 ? 2 : 0);
      ctx.fillStyle = tint;
      ctx.globalAlpha = lerp(0.95, 0.4, own) * (1 - print);
      if (ctx.globalAlpha < 0.01) continue;
      const wide = lerp(step - 1.5, step + 0.3, own);
      if (c.runs.length === 0) {
        const left = h * (1 - own);
        if (left > 0.5) ctx.fillRect(c.x, mid - left / 2, wide, left);
        continue;
      }
      const inkTotal = c.runs.reduce((sum, [a, b]) => sum + b - a, 0);
      let y = mid - h / 2;
      for (const [a, b] of c.runs) {
        const part = (h * (b - a)) / inkTotal;
        const from = lerp(y, a, own);
        const to = lerp(y + part, b, own);
        ctx.fillRect(c.x, from, wide, to - from);
        y += part;
      }
    }

    if (print > 0) {
      ctx.font = this.font;
      ctx.fillStyle = tint;
      this.rows.forEach((row, r) => {
        const y = r * rowHeight + this.baseline;
        ctx.globalAlpha = 0.4 * print;
        ctx.fillText(row, 0, y);
        const start = this.rowStarts[r]!;
        const reach = clamp((sing - start) * this.rows.length) * (this.wide + 60);
        if (reach <= 0) return;
        const light = ctx.createLinearGradient(reach - 60, 0, reach, 0);
        light.addColorStop(0, tint);
        light.addColorStop(1, `${tint}00`);
        ctx.globalAlpha = print;
        ctx.fillStyle = light;
        ctx.fillText(row, 0, y);
        ctx.fillStyle = tint;
      });
    }
    ctx.globalAlpha = 1;
  }
}

/** Splits words over rows so that the rows are about equally long. */
function splitRows(words: string[], count: number): string[] {
  const total = words.join(' ').length;
  const rows: string[][] = [[]];
  let used = 0;
  for (const word of words) {
    if (rows.length < count && used + word.length / 2 > (total / count) * rows.length) rows.push([]);
    rows.at(-1)!.push(word);
    used += word.length + 1;
  }
  return rows.map((row) => row.join(' '));
}

function wordSpans(ctx: CanvasRenderingContext2D, row: string): [number, number][] {
  let before = '';
  return row.split(' ').map((word) => {
    const from = ctx.measureText(before).width;
    const to = ctx.measureText(before + word).width;
    before += `${word} `;
    return [from, to];
  });
}

function strokes(image: ImageData, x: number, top: number, bottom: number): [number, number][] {
  const runs: [number, number][] = [];
  const column = Math.min(image.width - 1, Math.floor(x));
  let start = -1;
  for (let y = top; y <= bottom; y++) {
    const on = y < bottom && image.data[(y * image.width + column) * 4 + 3]! > 110;
    if (on && start < 0) start = y;
    if (!on && start >= 0) {
      runs.push([start, y]);
      start = -1;
    }
  }
  return runs;
}
