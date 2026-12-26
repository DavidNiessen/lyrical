import { callMeBack, lateKiosk, records } from '../data/records';
import { path } from '../lib/paths';
import { Lyrics } from './lyrics';
import { Stage } from './stage';
import { WaveWords } from './words';

const $ = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!;
const clamp = (v: number) => Math.min(1, Math.max(0, v));
const ease = (v: number) => {
  const t = clamp(v);
  return t * t * (3 - 2 * t);
};

const root = document.documentElement;
const still = matchMedia('(prefers-reduced-motion: reduce)');
const hero = $('#hero');
const pour = $('#pour');
const words = $('#words');
const mix = $('#mix');
const slot = $('#sleeve');
const fader = $<HTMLInputElement>('#fader');
const nowTitle = $('#now-title');
const nowCover = $<HTMLImageElement>('#now-cover');
const playButton = $('#play');
const steps = [...document.querySelectorAll<HTMLElement>('#words [data-step]')];

const stage = Stage.create($<HTMLCanvasElement>('#stage'));
const heroLyrics = new Lyrics($('#hero-lyrics'));
const outLyrics = new Lyrics($('#out-lyrics'));
const inLyrics = new Lyrics($('#in-lyrics'));

let playing = !still.matches;
let sleeve = 'salt-flats';
let clock = 20;
let last = performance.now();
let scroll = scrollY;
let queued = false;
/** Goes from 0 to 1 after another sleeve is picked, to pour it out again. */
let repour = 1;
let faderTouched = false;
let faderRun = -1;
let shown = '';

/** How far a section has come into view, and how far it has been scrolled through. */
function progress(section: HTMLElement): { enter: number; through: number } {
  const top = section.offsetTop - scroll;
  const room = section.offsetHeight - innerHeight;
  return { enter: clamp(1 - top / innerHeight), through: room > 0 ? clamp(-top / room) : top <= 0 ? 1 : 0 };
}

function showRecord(id: string): void {
  if (id === shown) return;
  shown = id;
  const record = records.find((r) => r.id === id)!;
  root.style.setProperty('--tint', record.tint);
  nowTitle.textContent = record.title;
  nowCover.src = path(record.cover);
}

const tintOf = (id: string) => records.find((r) => r.id === id)!.tint;

function setFader(value: number): void {
  fader.value = String(Math.round(value * 1000));
  describeFader();
}

function describeFader(): void {
  const v = Number(fader.value) / 1000;
  fader.style.setProperty('--at', String(v));
  fader.setAttribute(
    'aria-valuetext',
    v < 0.05 ? `Only ${callMeBack.title}` : v > 0.95 ? `Only ${lateKiosk.title}` : `${Math.round(v * 100)}% ${lateKiosk.title}`,
  );
}

const wave = new WaveWords($<HTMLCanvasElement>('#wave'), callMeBack.lines[0]!.text, () => request());

function update(dt: number): void {
  const moving = playing && !still.matches;
  scroll = moving && Math.abs(scrollY - scroll) > 0.3 ? scroll + (scrollY - scroll) * (1 - Math.exp(-dt * 14)) : scrollY;

  const atPour = progress(pour);
  const atWords = progress(words);
  const atMix = progress(mix);
  const afterMix = clamp((scroll - mix.offsetTop - mix.offsetHeight + innerHeight) / innerHeight);

  if (repour < 1) repour = Math.min(1, repour + dt / 2.6);
  if (faderRun >= 0 && !faderTouched) {
    faderRun += dt / 5.5;
    setFader(ease(faderRun));
    if (faderRun >= 1) faderRun = -1;
  }
  const faded = Number(fader.value) / 1000;

  // Which records are on, from the top of the page to the bottom.
  let a = lateKiosk.id;
  let b = lateKiosk.id;
  let blend = 0;
  let melt = 1;
  let light = 1;
  let record = lateKiosk.id;
  if (atMix.enter >= 1) {
    a = callMeBack.id;
    b = lateKiosk.id;
    blend = Math.max(faded, ease(afterMix));
    record = blend > 0.5 ? b : a;
  } else if (atWords.enter > 0) {
    a = sleeve;
    b = callMeBack.id;
    blend = ease(atWords.enter);
    light = 1 - 0.62 * ease(atWords.enter * 2 - 1) * (1 - ease(atMix.enter));
    record = blend > 0.5 ? b : a;
  } else if (atPour.enter > 0.5 || (still.matches && atPour.enter > 0)) {
    a = b = sleeve;
    record = sleeve;
    melt = still.matches ? 1 : ease((atPour.through - 0.1) / 0.62) * ease(repour);
  } else {
    light = 1 - ease(atPour.enter * 2);
  }
  showRecord(record);

  if (stage) {
    const box = slot.getBoundingClientRect();
    stage.a = a;
    stage.b = b;
    stage.mix = blend;
    stage.melt = melt;
    stage.light = light;
    stage.sleeve = {
      x: box.left + box.width / 2,
      y: box.top + box.height / 2,
      half: box.width / 2,
      opacity: ease(atPour.enter * 2 - 1),
    };
    if (moving) clock += dt;
    // A soft swell at the tempo of the track, half as fast as the beat.
    stage.draw(clock, moving ? (0.5 + 0.5 * Math.cos(clock * Math.PI * 2 * 0.52)) ** 2 : 0.3);
  }

  const reading = still.matches ? 1 : atWords.through;
  if (atWords.enter > 0 && atMix.enter < 1) {
    wave.draw(reading, tintOf(callMeBack.id));
    const step = reading < 0.24 ? 0 : reading < 0.6 ? 1 : 2;
    steps.forEach((el, i) => el.toggleAttribute('data-on', i <= step));
  }

  if (moving) {
    if (scroll < hero.offsetHeight) heroLyrics.play(dt);
    if (atMix.enter > 0 && afterMix < 1) {
      if (faded < 0.7) outLyrics.play(dt);
      if (faded > 0.4) inLyrics.play(dt);
    }
  }
  root.toggleAttribute('data-mixing', atMix.enter > 0.3 && afterMix < 0.7);
  mix.style.setProperty('--out', String(1 - ease((faded - 0.32) / 0.2)));
  mix.style.setProperty('--in', String(ease((faded - 0.44) / 0.2)));
}

function frame(now: number): void {
  queued = false;
  const dt = Math.min((now - last) / 1000, 0.1);
  last = now;
  update(dt);
  if (playing && !document.hidden) request();
}

function request(): void {
  if (queued) return;
  queued = true;
  requestAnimationFrame(frame);
}

function setPlaying(on: boolean): void {
  playing = on;
  root.classList.toggle('is-paused', !on);
  playButton.setAttribute('aria-label', on ? 'Pause the animations' : 'Play the animations');
  last = performance.now();
  request();
}

playButton.addEventListener('click', () => setPlaying(!playing));
still.addEventListener('change', () => setPlaying(!still.matches));
addEventListener('scroll', request, { passive: true });
addEventListener('resize', request);
document.addEventListener('visibilitychange', () => {
  last = performance.now();
  request();
});

for (const input of document.querySelectorAll<HTMLInputElement>('input[name="sleeve"]')) {
  input.addEventListener('change', () => {
    sleeve = input.value;
    repour = 0;
    $<HTMLImageElement>('#sleeve img').src = path(records.find((r) => r.id === sleeve)!.cover);
    request();
  });
}

for (const event of ['pointerdown', 'keydown'] as const) {
  fader.addEventListener(event, () => (faderTouched = true));
}
fader.addEventListener('input', () => {
  describeFader();
  request();
});
describeFader();

// Shows one mix by itself the first time the crossfader is on screen.
new IntersectionObserver(
  ([entry], observer) => {
    if (!entry?.isIntersecting) return;
    observer.disconnect();
    if (playing && !faderTouched) setTimeout(() => (faderRun = 0), 1400);
  },
  { threshold: 1 },
).observe(fader);

setPlaying(playing);
if (still.matches) {
  for (const lyrics of [heroLyrics, outLyrics, inLyrics]) {
    lyrics.time = 1.6;
    lyrics.render(0);
  }
}
document.fonts.load('800 100px "Mona Sans Variable"').then(() => {
  wave.refresh();
  request();
});
if (stage) {
  stage
    .load(records, path)
    .then(() => {
      root.classList.add('has-stage');
      request();
    })
    .catch((error: unknown) => console.warn('The animated background is off:', error));
}
