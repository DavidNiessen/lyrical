import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  Choice,
  Display,
  Levels,
  Line,
  Look,
  Lyrics,
  Overview,
  Preferences,
  Progress,
  Report,
  SetState,
  Source,
  Track,
} from './types';

interface Events {
  progress: Progress;
  track: Track;
  /** The list of tracks changed. */
  tracks: null;
  /** The lyrics of this track changed. */
  lyrics: number;
  levels: Levels;
  decks: Report;
  state: SetState;
  look: Look;
  /** The display the stage is on. */
  stage: string | null;
}

/** Listens until the returned function is called. */
export function on<K extends keyof Events>(event: K, handle: (payload: Events[K]) => void): () => void {
  const stop = listen<Events[K]>(event, (message) => handle(message.payload));
  return () => void stop.then((end) => end());
}

export const api = {
  overview: () => invoke<Overview>('overview'),
  tracks: () => invoke<Track[]>('tracks'),
  track: (id: number) => invoke<Track | null>('track', { id }),
  lyrics: (id: number) => invoke<Lyrics | null>('lyrics', { id }),
  async cover(id: number): Promise<Blob | null> {
    const data = await invoke<ArrayBuffer>('cover', { id });
    return data.byteLength > 0 ? new Blob([data], { type: 'image/jpeg' }) : null;
  },
  /** Part of a track as a small wave file. */
  excerpt: async (id: number, from: number, to: number) =>
    new Blob([await invoke<ArrayBuffer>('excerpt', { id, from, to })], { type: 'audio/wav' }),
  chooseFolder: () => invoke<string[]>('choose_folder'),
  removeFolder: (folder: string) => invoke<string[]>('remove_folder', { folder }),
  scan: () => invoke<void>('scan'),
  showFile: (id: number) => invoke<void>('show_file', { id }),
  prefer: (preferences: Preferences) => invoke<void>('prefer', { preferences }),
  pause: (paused: boolean) => invoke<void>('pause', { paused }),
  prepareLyrics: (id: number) => invoke<void>('prepare_lyrics', { id }),
  saveLyrics: (id: number, lyrics: Lyrics) => invoke<void>('save_lyrics', { id, lyrics }),
  retime: (id: number, start: number, end: number, text: string) =>
    invoke<Line>('retime', { id, start, end, text }),
  sources: () => invoke<Source[]>('sources'),
  chooseSource: (choice: Choice) => invoke<void>('choose_source', { choice }),
  startSet: () => invoke<void>('start_set'),
  endSet: () => invoke<void>('end_set'),
  setLook: (look: Look) => invoke<void>('set_look', { look }),
  displays: () => invoke<Display[]>('displays'),
  openStage: (display: string | null) => invoke<void>('open_stage', { display }),
  closeStage: () => invoke<void>('close_stage'),
};
