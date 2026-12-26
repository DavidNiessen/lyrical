import type { Palette, Rgb } from '../shared/types';

const VERTEX = `#version 300 es
void main() {
  vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;

uniform vec2 uSize;
uniform float uTime;
uniform vec3 uShares;
uniform vec3 uSeeds;
uniform vec3 uPulse;   // low, mid and high, already smooth
uniform float uLight;
uniform float uOpen;   // 1 while nobody sings
uniform sampler2D uFirst;
uniform sampler2D uSecond;
uniform sampler2D uThird;
out vec4 outColor;

vec4 weights(float v) {
  vec4 n = vec4(1.0, 2.0, 3.0, 4.0) - v;
  vec4 s = n * n * n;
  float x = s.x;
  float y = s.y - 4.0 * s.x;
  float z = s.z - 4.0 * s.y + 6.0 * s.x;
  return vec4(x, y, z, 6.0 - x - y - z) / 6.0;
}

// Bicubic lookup in one mip level. A tiny level stretched over a whole screen
// would show square blocks otherwise.
vec3 smoothLevel(sampler2D tex, vec2 uv, float level) {
  vec2 size = vec2(textureSize(tex, int(level)));
  vec2 p = uv * size - 0.5;
  vec2 f = fract(p);
  p -= f;
  vec4 wx = weights(f.x), wy = weights(f.y);
  vec4 c = p.xxyy + vec2(-0.5, 1.5).xyxy;
  vec4 s = vec4(wx.xz + wx.yw, wy.xz + wy.yw);
  vec4 o = (c + vec4(wx.yw, wy.yw) / s) / size.xxyy;
  float sx = s.x / (s.x + s.y), sy = s.z / (s.z + s.w);
  return mix(
    mix(textureLod(tex, o.yw, level).rgb, textureLod(tex, o.xw, level).rgb, sx),
    mix(textureLod(tex, o.yz, level).rgb, textureLod(tex, o.xz, level).rgb, sx), sy);
}

vec2 drift(vec2 p, float t, float amount) {
  for (float i = 1.0; i < 4.0; i++) {
    p += amount / i * vec2(
      sin(p.y * 1.9 * i + t * 0.31 + i * 1.7),
      cos(p.x * 1.6 * i - t * 0.27 + i * 2.3));
  }
  return p;
}

vec2 turn(vec2 p, float a) {
  float c = cos(a), s = sin(a);
  return mat2(c, -s, s, c) * p;
}

// Pulls bright colours down, so that words stand out in front of any cover,
// and lifts very dark covers a little.
vec3 calm(vec3 c) {
  float grey = dot(c, vec3(0.2126, 0.7152, 0.0722));
  c = max(mix(vec3(grey), c, 1.25), 0.0);
  // Black and white covers get deeper shadows, or they turn into flat grey.
  float high = max(c.r, max(c.g, c.b));
  float hue = (high - min(c.r, min(c.g, c.b))) / max(high, 0.001);
  return c * mix(0.13 / (0.3 + grey), 0.23 / (0.15 + grey), smoothstep(0.08, 0.4, hue));
}

// Two turning copies of the cover that slowly fold into each other.
vec3 field(sampler2D tex, vec2 p, float seed) {
  float t = uTime + seed * 40.0;
  float zoom = 0.9 - uPulse.x * 0.05;
  vec2 q = drift(turn(p, sin(t * 0.045) * 0.7 + seed) * zoom, t, 0.32 + uPulse.y * 0.05);
  vec2 r = drift(turn(p.yx, cos(t * 0.036) * 0.9 - seed) * zoom * 0.7, t * 0.8 + 19.0, 0.4);
  vec3 a = smoothLevel(tex, q * 0.5 + 0.5, 4.0);
  vec3 b = smoothLevel(tex, r * 0.5 + 0.5, 5.0);
  float veil = 0.5 + 0.5 * sin(q.x * 1.7 + r.y * 1.3 + t * 0.12);
  return calm(mix(a, b, 0.25 + 0.4 * veil));
}

float grain(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))) - 0.5;
}

void main() {
  vec2 px = vec2(gl_FragCoord.x, uSize.y - gl_FragCoord.y);
  vec2 p = (px * 2.0 - uSize) / max(uSize.x, uSize.y);

  // During a mix the tracks meet along slow folds instead of fading evenly.
  vec2 fold = drift(p * 1.3, uTime * 0.6, 0.5);
  vec3 lean = vec3(sin(fold.x * 2.1), sin(fold.y * 2.4 + 2.0), sin((fold.x + fold.y) * 1.8 + 4.0));
  vec3 contest = uShares * (1.0 - uShares);
  vec3 share = max(uShares + lean * contest * 1.5, 0.0);
  share = smoothstep(0.0, 1.0, share / max(share.x + share.y + share.z, 1e-4));
  share /= max(share.x + share.y + share.z, 1e-4);

  vec3 colour = vec3(0.0);
  if (share.x > 0.002) colour += field(uFirst, p, uSeeds.x) * share.x;
  if (share.y > 0.002) colour += field(uSecond, p, uSeeds.y) * share.y;
  if (share.z > 0.002) colour += field(uThird, p, uSeeds.z) * share.z;

  // Darker on the left, where the words are, and open while nobody sings.
  float shade = 0.5 + 0.5 * smoothstep(-1.1, 0.7, p.x + p.y * 0.2);
  shade = mix(shade, 0.98, uOpen * 0.75);
  shade *= 1.0 - 0.28 * dot(p, p);
  // The kick is a swell of light that starts in one corner, not a flash.
  float swell = smoothstep(1.5, 0.0, length(p - vec2(0.55, 0.35) + 0.2 * sin(uTime * vec2(0.11, 0.13))));
  colour *= shade * shade * (0.8 + uPulse.x * 0.45 * swell + uPulse.z * 0.06) * uLight * uLight;
  // Mixing happens in linear light. The last step goes back to the screen's scale.
  colour = pow(max(colour, 0.0), vec3(1.0 / 2.2));
  outColor = vec4(colour + grain(gl_FragCoord.xy) / 200.0, 1.0);
}`;

/** The cover is stored this large. The shader reads its small mip levels. */
const SIDE = 256;
/** More pixels would not show, because everything is blurred. */
const WIDEST = 1280;

export interface Cover {
  texture: WebGLTexture;
  seed: number;
}

export interface Scene {
  covers: { cover: Cover; share: number }[];
  time: number;
  pulse: [number, number, number];
  light: number;
  open: number;
}

/** The moving picture behind the words. */
export class Picture {
  private readonly gl: WebGL2RenderingContext;
  private readonly at = new Map<string, WebGLUniformLocation | null>();
  private readonly idle: WebGLTexture;

  constructor(private readonly canvas: HTMLCanvasElement) {
    const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false });
    if (!gl) throw new Error('This computer cannot draw the background (WebGL 2 is missing).');
    this.gl = gl;
    const program = gl.createProgram();
    for (const [kind, source] of [
      [gl.VERTEX_SHADER, VERTEX],
      [gl.FRAGMENT_SHADER, FRAGMENT],
    ] as const) {
      const shader = gl.createShader(kind)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS) && !gl.isContextLost()) {
      throw new Error(gl.getProgramInfoLog(program) ?? 'The background could not be prepared.');
    }
    gl.useProgram(program);
    gl.bindVertexArray(gl.createVertexArray());
    for (const name of ['uSize', 'uTime', 'uShares', 'uSeeds', 'uPulse', 'uLight', 'uOpen']) {
      this.at.set(name, gl.getUniformLocation(program, name));
    }
    ['uFirst', 'uSecond', 'uThird'].forEach((name, unit) => {
      gl.uniform1i(gl.getUniformLocation(program, name), unit);
    });
    this.idle = this.upload(new ImageData(new Uint8ClampedArray([0, 0, 0, 255]), 1, 1));
  }

  private upload(source: TexImageSource): WebGLTexture {
    const { gl } = this;
    const texture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.SRGB8_ALPHA8, gl.RGBA, gl.UNSIGNED_BYTE, source);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.MIRRORED_REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.MIRRORED_REPEAT);
    return texture;
  }

  /** Prepares a cover, or a painting in the track's colours without one. */
  async load(picture: Blob | null, palette: Palette, seed: number): Promise<Cover> {
    const canvas = new OffscreenCanvas(SIDE, SIDE);
    const ctx = canvas.getContext('2d')!;
    const image = picture && (await createImageBitmap(picture).catch(() => null));
    if (image) {
      ctx.imageSmoothingQuality = 'high';
      ctx.drawImage(image, 0, 0, SIDE, SIDE);
      image.close();
    } else {
      paint(ctx, palette.colors, seed);
    }
    return { texture: this.upload(canvas), seed: (seed % 97) / 97 };
  }

  release(cover: Cover): void {
    this.gl.deleteTexture(cover.texture);
  }

  resize(width: number, height: number): void {
    const scale = Math.min(1, WIDEST / Math.max(width, 1));
    this.canvas.width = Math.max(1, Math.round(width * scale));
    this.canvas.height = Math.max(1, Math.round(height * scale));
  }

  draw(scene: Scene): void {
    const { gl } = this;
    const shares: Rgb = [0, 0, 0];
    const seeds: Rgb = [0, 0, 0];
    for (let unit = 0; unit < 3; unit++) {
      const entry = scene.covers[unit];
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(gl.TEXTURE_2D, entry?.cover.texture ?? this.idle);
      shares[unit] = entry?.share ?? 0;
      seeds[unit] = entry?.cover.seed ?? 0;
    }
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.uniform2f(this.at.get('uSize')!, this.canvas.width, this.canvas.height);
    gl.uniform1f(this.at.get('uTime')!, scene.time);
    gl.uniform3f(this.at.get('uShares')!, ...shares);
    gl.uniform3f(this.at.get('uSeeds')!, ...seeds);
    gl.uniform3f(this.at.get('uPulse')!, ...scene.pulse);
    gl.uniform1f(this.at.get('uLight')!, scene.light);
    gl.uniform1f(this.at.get('uOpen')!, scene.open);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  destroy(): void {
    this.gl.getExtension('WEBGL_lose_context')?.loseContext();
  }
}

/** Soft pools of colour, for tracks without a cover. */
function paint(ctx: OffscreenCanvasRenderingContext2D, colors: Rgb[], seed: number): void {
  const css = (color: Rgb, alpha: number) => `rgb(${color.join(' ')} / ${alpha})`;
  const dark = colors.at(-1) ?? [20, 18, 24];
  ctx.fillStyle = css(dark, 1);
  ctx.fillRect(0, 0, SIDE, SIDE);
  colors.slice(0, -1).forEach((color, i) => {
    // The golden angle keeps the pools apart, whatever their number.
    const angle = seed + i * 2.4;
    const x = SIDE * (0.5 + 0.34 * Math.cos(angle));
    const y = SIDE * (0.5 + 0.34 * Math.sin(angle));
    const pool = ctx.createRadialGradient(x, y, 0, x, y, SIDE * (0.62 - i * 0.07));
    pool.addColorStop(0, css(color, 1));
    pool.addColorStop(1, css(color, 0));
    ctx.fillStyle = pool;
    ctx.fillRect(0, 0, SIDE, SIDE);
  });
}
