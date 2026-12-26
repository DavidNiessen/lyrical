import { emit } from '@tauri-apps/api/event';
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import type { Deck, Line, Look, Lyrics, Overview, Progress, Rgb, Track } from '../shared/types';

/** Everything here is made up: names, words and covers. */
const NAMES = [
  ['Late Kiosk', 'Nela Brandt'],
  ['Call Me Back at Four', 'Oskar Vey'],
  ['Paper Lanterns (Hardgroove Edit)', 'Mira Solen, KESSEL'],
  ['Night Bus to Nowhere', 'The Lowland Choir'],
  ['Concrete Garden (Extended Mix)', 'Ilja Roth'],
  ['Undertow', 'Pale Harbour'],
  ['Second Sunrise (Bootleg)', 'Nela Brandt, DJ Farbe'],
  ['Static Heart', 'Jonna Lind'],
  ['Room Without a Clock', 'Oskar Vey'],
  ['Red Umbrella (Schranz Rework)', 'Tomte Falk'],
  ['Halfway Down the Hill', 'Ava Moreno'],
  ['Kilowatt', 'KESSEL'],
] as const;

const VERSES = [
  [
    'We left the lights on in the kitchen',
    'and walked until the streets ran out',
    'you said the morning never listens',
    'so we taught it how to shout',
    'Hold on to the colour of the evening',
    'hold on when the bassline disappears',
    'everything we lost along the river',
    'comes back louder than the years',
  ],
  [
    'Call me back at four',
    'when the city talks in whispers',
    'I will leave the door',
    'open just enough to miss you',
    'Turn it up, turn it over',
    'let the window shake',
    'we are only getting closer',
    'with every wrong turn that we take',
  ],
];

const HUES: Rgb[][] = [
  [
    [226, 92, 30],
    [246, 180, 96],
    [72, 96, 170],
    [28, 14, 12],
  ],
  [
    [30, 120, 128],
    [214, 72, 110],
    [18, 40, 66],
    [236, 208, 180],
  ],
  [
    [120, 60, 190],
    [240, 110, 70],
    [24, 18, 52],
    [70, 150, 220],
  ],
  [
    [196, 32, 44],
    [40, 12, 18],
    [244, 196, 120],
    [90, 30, 60],
  ],
];
const TINTS: Rgb[] = [
  [255, 231, 208],
  [214, 244, 242],
  [232, 220, 255],
  [255, 226, 222],
];

const tracks: Track[] = NAMES.map(([title, artist], i) => ({
  id: i + 1,
  path: `/Music/${title} - ${artist}.flac`,
  title,
  artist,
  album: null,
  genre: ['Techno', 'House', 'Schranz'][i % 3]!,
  tempo: 124 + ((i * 7) % 30),
  seconds: 190 + ((i * 53) % 200),
  palette: { colors: HUES[i % 4]!, text: TINTS[i % 4]! },
  hasCover: i % 5 !== 4,
  recognizable: i !== 7,
  lyrics: (['ready', 'edited', 'ready', 'empty', 'ready', 'waiting'] as const)[i % 6]!,
  lines: i % 6 === 3 || i % 6 === 5 ? 0 : 40,
  unsure: i % 4 === 2 ? 5 : 0,
  problem: i === 7 ? 'the file is damaged' : null,
}));

function sing(id: number): Lyrics {
  const verse = VERSES[id % 2]!;
  const lines: Line[] = [];
  let at = 6;
  for (let round = 0; round < 7; round++) {
    verse.forEach((text, i) => {
      const words = text.split(' ').map((word) => {
        const start = at;
        at += 0.16 + word.length * 0.055 + (word.length > 7 ? 0.35 : 0);
        return { text: word, start, end: at - 0.03, confidence: 0.8 };
      });
      at += 0.45;
      lines.push({
        words,
        origin: i % 3 === 0 ? 'published' : 'heard',
        confidence: 0.8,
        hidden: id % 4 === 3 && i === 5,
      });
    });
    at += round % 2 ? 14 : 2;
  }
  return {
    language: 'en',
    reference: { id: 1, title: 'Late Kiosk', artist: 'Nela Brandt', coverage: 0.91 },
    lines,
  };
}

async function draw(id: number): Promise<ArrayBuffer> {
  const colors = HUES[(id - 1) % 4]!;
  const canvas = new OffscreenCanvas(480, 480);
  const ctx = canvas.getContext('2d')!;
  const css = (c: Rgb) => `rgb(${c.join(' ')})`;
  ctx.fillStyle = css(colors[2]!);
  ctx.fillRect(0, 0, 480, 480);
  ctx.fillStyle = css(colors[0]!);
  ctx.beginPath();
  ctx.arc(160 + (id % 3) * 80, 210, 150, 0, 7);
  ctx.fill();
  ctx.fillStyle = css(colors[1]!);
  ctx.fillRect(0, 300 + (id % 4) * 20, 480, 60);
  ctx.fillStyle = css(colors[3]!);
  ctx.fillRect(330, 0, 70, 480);
  return (await canvas.convertToBlob({ type: 'image/jpeg' })).arrayBuffer();
}

const asked = new URLSearchParams(location.search);
let look: Look = { size: 1, light: 1, movement: 0.5, titles: true, ahead: 0 };
let live = asked.has('live') || location.pathname.includes('stage');
let folders = asked.has('empty') ? [] : ['/Music/Sets', '/Volumes/USB/Techno'];
const begun = performance.now() / 1000 - Number(asked.get('at') ?? 0);

const progress: Progress = {
  activity: 'lyrics',
  done: 38,
  total: 250,
  track: 6,
  part: 0.42,
  secondsLeft: 9_400,
  problem: null,
};

// The first minutes with a new library.
if (asked.has('new')) {
  Object.assign(progress, {
    activity: 'listening',
    done: 5,
    total: 12,
    track: null,
    part: 0,
    secondsLeft: 380,
  });
  for (const track of tracks) Object.assign(track, { lyrics: 'waiting', lines: 0, unsure: 0 });
}

const overview = (): Overview => ({
  version: '0.0.0',
  folders,
  preferences: { lyrics: !asked.has('empty'), online: true, restWhileLive: true, processorOnly: false },
  look,
  choice: { source: null, pair: 0 },
  progress: asked.has('empty') ? { ...progress, activity: 'idle', track: null } : progress,
  paused: false,
  state: live ? { state: 'listening' } : { state: 'off' },
  stage: null,
  modelsInstalled: !asked.has('empty') && !asked.has('new'),
  modelsBytes: 2_301_761_709,
});

/** A mix that goes back and forth between two decks. */
function decks(now: number): Deck[] {
  const round = 40;
  const turn = Math.floor(now / round);
  const x = Math.min(Math.max((now % round) - 26, 0) / 12, 1);
  const deck = (n: number, presence: number, bass: number): Deck => ({
    track: (n % 3) + 1,
    run: n,
    position: now - n * round + 26,
    rate: 1,
    presence,
    bass,
    confidence: 0.9,
  });
  const out = [deck(turn, 1 - x, x < 0.5 ? 1 : 0)];
  if (x > 0) out.push(deck(turn + 1, x, x < 0.5 ? 0 : 1));
  return out.filter((d) => d.presence > 0.02);
}

export async function pretend(): Promise<void> {
  mockWindows(location.pathname.includes('stage') ? 'stage' : 'main');
  mockIPC(
    (command, payload) => {
      const args = payload as Record<string, unknown>;
      const id = args?.id as number;
      switch (command) {
        case 'overview':
          return overview();
        case 'tracks':
          return asked.has('empty') ? [] : tracks;
        case 'track':
          return tracks.find((t) => t.id === id) ?? null;
        case 'lyrics':
          return tracks.find((t) => t.id === id)?.lines ? sing(id) : null;
        case 'cover':
          return tracks.find((t) => t.id === id)?.hasCover ? draw(id) : new ArrayBuffer(0);
        case 'choose_folder':
          folders = [...folders, '/Music/New'];
          return folders;
        case 'remove_folder':
          folders = folders.filter((f) => f !== args.folder);
          return folders;
        case 'retime':
          return {
            words: (args.text as string).split(/\s+/).map((text, i) => ({
              text,
              start: (args.start as number) + i * 0.2,
              end: (args.start as number) + i * 0.2 + 0.18,
              confidence: 0.9,
            })),
            origin: 'edited',
            confidence: 1,
            hidden: false,
          } satisfies Line;
        case 'sources':
          return [
            { id: 'a', name: 'Speakers', kind: 'playback', channels: 2, isDefault: true },
            { id: 'b', name: 'Headphones', kind: 'playback', channels: 2, isDefault: false },
            { id: 'c', name: 'Four channel controller', kind: 'input', channels: 8, isDefault: false },
          ];
        case 'displays':
          return [
            { id: '0,0', width: 2560, height: 1440, inUse: true },
            { id: '2560,0', width: 1920, height: 1080, inUse: false },
          ];
        case 'open_stage':
          void emit('stage', '2560,0');
          return null;
        case 'close_stage':
          void emit('stage', null);
          return null;
        case 'start_set':
        case 'end_set':
          live = command === 'start_set';
          void emit('state', { state: live ? 'listening' : 'off' });
          return null;
        case 'set_look':
          look = args.look as Look;
          void emit('look', look);
          return null;
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
  const now = () => performance.now() / 1000 - begun;
  setInterval(() => live && void emit('decks', { decks: decks(now()), at: Date.now() }), 232);
  setInterval(() => {
    if (!live) return;
    const beat = (now() * 2.2) % 1;
    void emit('levels', {
      low: Math.exp(-beat * 5),
      mid: 0.5 + 0.3 * Math.sin(now()),
      high: Math.exp(-((beat + 0.5) % 1) * 7) * 0.7,
      peak: 0.5 + 0.3 * Math.exp(-beat * 5),
    });
  }, 33);
}
