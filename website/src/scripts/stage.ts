/**
 * The moving background. One full-page canvas shows a sleeve either as it is
 * printed or melted into a slow field of its own colours, and blends between
 * two records the way a mix does.
 */
import type { Record } from '../data/records';
import { FRAGMENT, VERTEX } from './shader';

/** Colours for a file without artwork, always the same for the same name. */
export function coloursFromName(name: string): HTMLCanvasElement {
  let state = 2166136261;
  for (const char of name) state = Math.imul(state ^ char.charCodeAt(0), 16777619);
  const next = () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 512;
  const ctx = canvas.getContext('2d')!;
  const hue = next() * 360;
  ctx.fillStyle = `hsl(${hue} 45% 12%)`;
  ctx.fillRect(0, 0, 512, 512);
  const spots = [[0, 46], [38, 52], [-46, 34], [170, 40], [12, 22]] as const;
  for (const [shift, lightness] of spots) {
    const x = next() * 512;
    const y = next() * 512;
    const spot = ctx.createRadialGradient(x, y, 0, x, y, 230 + next() * 120);
    spot.addColorStop(0, `hsl(${hue + shift} 62% ${lightness}%)`);
    spot.addColorStop(1, `hsl(${hue + shift} 62% ${lightness}% / 0)`);
    ctx.fillStyle = spot;
    ctx.fillRect(0, 0, 512, 512);
  }
  return canvas;
}

const UNIFORMS = [
  'uSize', 'uSleeve', 'uTime', 'uMelt', 'uMix', 'uLight', 'uPulse', 'uPrint', 'uFieldA', 'uFieldB',
] as const;

export class Stage {
  /** Record shown when `mix` is 0, and the one whose sleeve can be seen. */
  a = '';
  /** Record shown when `mix` is 1. */
  b = '';
  mix = 0;
  melt = 1;
  light = 1;
  sleeve = { x: 0, y: 0, half: 100, opacity: 1 };

  private at = {} as { [K in (typeof UNIFORMS)[number]]: WebGLUniformLocation | null };
  private prints = new Map<string, WebGLTexture>();
  private fields = new Map<string, WebGLTexture>();

  static create(canvas: HTMLCanvasElement): Stage | null {
    const gl = canvas.getContext('webgl2', {
      alpha: false,
      antialias: false,
      powerPreference: 'low-power',
    });
    if (!gl) return null;
    try {
      return new Stage(canvas, gl);
    } catch (error) {
      console.warn('The animated background is off:', error);
      return null;
    }
  }

  private constructor(
    private canvas: HTMLCanvasElement,
    private gl: WebGL2RenderingContext,
  ) {
    const program = gl.createProgram();
    const logs: (string | null)[] = [];
    for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
      const shader = gl.createShader(type)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
      logs.push(gl.getShaderInfoLog(shader));
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(logs.filter(Boolean).join('\n') || 'shader did not link');
    }
    gl.useProgram(program);
    for (const name of UNIFORMS) this.at[name] = gl.getUniformLocation(program, name);
    gl.uniform1i(this.at.uPrint, 0);
    gl.uniform1i(this.at.uFieldA, 1);
    gl.uniform1i(this.at.uFieldB, 2);
  }

  async load(records: Record[], url: (cover: string) => string): Promise<void> {
    await Promise.all(
      records.map(async (record) => {
        const image = new Image();
        image.src = url(record.cover);
        await image.decode();
        const print = this.texture(image);
        this.prints.set(record.id, print);
        this.fields.set(record.id, record.artwork ? print : this.texture(coloursFromName(record.title)));
      }),
    );
  }

  private texture(source: TexImageSource): WebGLTexture {
    const gl = this.gl;
    const texture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.MIRRORED_REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.MIRRORED_REPEAT);
    return texture;
  }

  draw(time: number, pulse: number): void {
    const { gl, canvas, at } = this;
    const a = this.fields.get(this.a);
    if (!a) return;
    const b = this.fields.get(this.b) ?? a;

    // A melted field has no detail, so it is drawn small and scaled up.
    const scale = this.melt < 0.999 ? Math.min(devicePixelRatio, 2) : 0.5;
    const w = Math.max(1, Math.round(canvas.clientWidth * scale));
    const h = Math.max(1, Math.round(canvas.clientHeight * scale));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    gl.viewport(0, 0, w, h);
    [this.prints.get(this.a) ?? a, a, b].forEach((texture, unit) => {
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(gl.TEXTURE_2D, texture);
    });
    const { x, y, half, opacity } = this.sleeve;
    gl.uniform2f(at.uSize, w, h);
    gl.uniform4f(at.uSleeve, x * scale, y * scale, half * scale, opacity);
    gl.uniform1f(at.uTime, time);
    gl.uniform1f(at.uMelt, this.melt);
    gl.uniform1f(at.uMix, this.mix);
    gl.uniform1f(at.uLight, this.light);
    gl.uniform1f(at.uPulse, pulse);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
}
