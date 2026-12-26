/** Mirrors what the desktop side sends. */

export type Rgb = [number, number, number];

export interface Palette {
  colors: Rgb[];
  text: Rgb;
}

export interface Track {
  id: number;
  path: string;
  title: string;
  artist: string;
  album: string | null;
  genre: string | null;
  tempo: number | null;
  seconds: number;
  palette: Palette;
  hasCover: boolean;
  recognizable: boolean;
  lyrics: 'waiting' | 'ready' | 'empty' | 'failed' | 'edited';
  lines: number;
  unsure: number;
  problem: string | null;
}

export interface Word {
  text: string;
  start: number;
  end: number;
  confidence: number;
}

export interface Line {
  words: Word[];
  origin: 'heard' | 'repeated' | 'published' | 'edited';
  confidence: number;
  hidden: boolean;
}

export interface Lyrics {
  language: string | null;
  reference: { id: number; title: string; artist: string; coverage: number } | null;
  lines: Line[];
}

export interface Deck {
  track: number;
  run: number;
  position: number;
  rate: number;
  presence: number;
  bass: number;
  confidence: number;
}

export interface Report {
  decks: Deck[];
  /** Milliseconds since 1970. */
  at: number;
}

export interface Levels {
  low: number;
  mid: number;
  high: number;
  peak: number;
}

export interface Look {
  size: number;
  light: number;
  movement: number;
  titles: boolean;
  ahead: number;
}

export interface Preferences {
  lyrics: boolean;
  online: boolean;
  restWhileLive: boolean;
  processorOnly: boolean;
}

export interface Progress {
  activity: 'idle' | 'scanning' | 'listening' | 'downloading' | 'lyrics' | 'paused' | 'resting';
  done: number;
  total: number;
  track: number | null;
  part: number;
  secondsLeft: number | null;
  problem: string | null;
}

export type SetState = { state: 'off' } | { state: 'listening' } | { state: 'waiting'; problem: string };

export interface Source {
  id: string;
  name: string;
  kind: 'playback' | 'input';
  channels: number;
  isDefault: boolean;
}

export interface Choice {
  source: string | null;
  pair: number;
}

export interface Display {
  id: string;
  width: number;
  height: number;
  inUse: boolean;
}

export interface Overview {
  version: string;
  folders: string[];
  preferences: Preferences;
  look: Look;
  choice: Choice;
  progress: Progress;
  paused: boolean;
  state: SetState;
  stage: string | null;
  modelsInstalled: boolean;
  modelsBytes: number;
}
