export const VERTEX = `#version 300 es
void main() {
  vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

export const FRAGMENT = `#version 300 es
precision highp float;

uniform vec2 uSize;
uniform vec4 uSleeve;   // centre x, centre y, half size, 0 to 1 opacity
uniform float uTime;
uniform float uMelt;
uniform float uMix;
uniform float uLight;
uniform float uPulse;
uniform sampler2D uPrint;
uniform sampler2D uFieldA;
uniform sampler2D uFieldB;
out vec4 outColor;

const vec3 NIGHT = vec3(0.035, 0.032, 0.038);

vec4 weights(float v) {
  vec4 n = vec4(1.0, 2.0, 3.0, 4.0) - v;
  vec4 s = n * n * n;
  float x = s.x;
  float y = s.y - 4.0 * s.x;
  float z = s.z - 4.0 * s.y + 6.0 * s.x;
  return vec4(x, y, z, 6.0 - x - y - z) / 6.0;
}

// Bicubic lookup in one mip level. Plain mip sampling shows square blocks
// when a tiny level is stretched over a whole screen.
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

vec3 smoothSample(sampler2D tex, vec2 uv, float level) {
  float low = floor(level);
  return mix(smoothLevel(tex, uv, low), smoothLevel(tex, uv, low + 1.0), level - low);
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

// Pulls bright colours down so that words always stand out in front of them.
vec3 calm(vec3 c) {
  float grey = dot(c, vec3(0.299, 0.587, 0.114));
  c = max(mix(vec3(grey), c, 1.35), 0.0);
  return c / (1.0 + 1.4 * grey);
}

// A sleeve's colours, spread over the screen and slowly folding into itself.
vec3 field(sampler2D tex, vec2 p, float seed) {
  float t = uTime + seed * 40.0;
  vec2 q = turn(p, sin(t * 0.045) * 0.7 + seed);
  q = drift(q * (0.92 - uPulse * 0.035), t, 0.34);
  vec3 c = calm(smoothSample(tex, q * 0.5 + 0.5, 5.1));
  return c * (0.98 + uPulse * 0.08);
}

float grain(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))) - 0.5;
}

void main() {
  vec2 px = vec2(gl_FragCoord.x, uSize.y - gl_FragCoord.y);
  vec2 p = (px * 2.0 - uSize) / max(uSize.x, uSize.y);
  float shade = 0.42 + 0.58 * smoothstep(-1.15, 0.55, p.x + p.y * 0.25);

  vec3 a = field(uFieldA, p, 0.0) * shade;
  vec3 colour = a;
  if (uMix > 0.001) {
    // The incoming record swirls in through the folds of the outgoing one.
    float fold = (drift(p * 1.4, uTime * 0.6, 0.5).x * 0.5 + p.y * 0.2) * (1.0 - abs(uMix * 2.0 - 1.0));
    float take = smoothstep(-0.55, 0.55, uMix * 2.2 - 1.1 + fold);
    colour = mix(a, field(uFieldB, p, 1.0) * shade, take);
  }
  colour = mix(NIGHT, colour, uLight);

  if (uMelt < 0.999) {
    float run = uMelt * uMelt * (3.0 - 2.0 * uMelt);
    vec2 local = (px - uSleeve.xy) / uSleeve.z;
    // The edge gives way first, then the picture flows out to the screen.
    vec2 bent = drift(local, uTime * 1.4, 0.42 * run);
    vec2 d = abs(bent) - 1.0;
    float reach = max(uSize.x, uSize.y) / uSleeve.z * 2.2;
    float edge = max(d.x, d.y) - run * run * reach;
    float soft = 2.0 / uSleeve.z + run * 1.6;
    float cover = 1.0 - smoothstep(-soft * 0.5, soft * 0.5, edge);
    vec3 print = smoothSample(uPrint, bent / (1.0 + run * 1.5) * 0.5 + 0.5, run * 5.1);
    print = mix(print, calm(print), smoothstep(0.02, 0.4, uMelt));
    vec3 poured = mix(print, a, smoothstep(0.3, 1.0, uMelt));
    float opacity = mix(uSleeve.w, 1.0, smoothstep(0.0, 0.3, uMelt));
    colour = mix(NIGHT, poured, cover * opacity);
    colour = mix(colour, a, smoothstep(0.82, 1.0, uMelt));
  }

  outColor = vec4(colour + grain(gl_FragCoord.xy) / 160.0, 1.0);
}`;
