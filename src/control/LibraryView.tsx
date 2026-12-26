import { useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../shared/api';
import type { Preferences, Track } from '../shared/types';
import { clock, count, gigabytes } from '../shared/words';
import type { ViewProps } from './App';
import { Art } from './Art';
import { LyricsEditor } from './LyricsEditor';

/** Nobody has listened for lyrics in this track yet. */
function isWaiting(track: Track): boolean {
  return track.lyrics === 'waiting' && track.problem === null;
}

const FILTERS = {
  all: { label: 'All', test: () => true },
  check: { label: 'To check', test: (track: Track) => track.unsure > 0 && track.lyrics !== 'edited' },
  coming: { label: 'Lyrics to come', test: isWaiting },
  without: { label: 'Without lyrics', test: (track: Track) => track.lines === 0 && !isWaiting(track) },
  problems: {
    label: 'Problems',
    test: (track: Track) => track.problem !== null || track.lyrics === 'failed',
  },
} as const;
type Filter = keyof typeof FILTERS;

export function LibraryView(props: ViewProps) {
  const { overview, tracks, change, attempt } = props;
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<Filter>('all');
  const [selected, setSelected] = useState<number | null>(null);
  const [settings, setSettings] = useState(false);
  const wanted = useDeferredValue(search);

  const shown = useMemo(() => {
    const parts = plain(wanted).split(' ').filter(Boolean);
    return tracks.filter((track) => {
      if (!FILTERS[filter].test(track)) return false;
      const text = plain(`${track.title} ${track.artist} ${track.genre ?? ''}`);
      return parts.every((part) => text.includes(part));
    });
  }, [tracks, wanted, filter]);
  const track = tracks.find((t) => t.id === selected);

  const add = () => attempt(api.chooseFolder().then((folders) => change({ folders })));
  if (overview.folders.length === 0) {
    return (
      <section className="welcome">
        <h1>Where is your music?</h1>
        <p>
          Lyrical goes through your music once and learns how every track sounds. Your files are only read,
          never changed.
        </p>
        <button className="main" onClick={add}>
          Choose a music folder
        </button>
      </section>
    );
  }
  return (
    <div className="library" data-open={track !== undefined || settings}>
      <section className="list">
        <div className="tools">
          <input
            type="search"
            placeholder="Search title, artist or genre"
            aria-label="Search"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
          />
          <div className="filters" role="group" aria-label="Show">
            {(Object.keys(FILTERS) as Filter[]).map((key) => {
              const amount = tracks.filter(FILTERS[key].test).length;
              if ((key === 'problems' || key === 'coming') && amount === 0 && filter !== key) return null;
              return (
                <button key={key} aria-pressed={filter === key} onClick={() => setFilter(key)}>
                  {FILTERS[key].label} <small>{amount.toLocaleString('en')}</small>
                </button>
              );
            })}
          </div>
          <button
            className="quiet"
            aria-expanded={settings}
            onClick={() => {
              setSettings(!settings);
              setSelected(null);
            }}
          >
            Folders and lyrics
          </button>
        </div>
        {overview.preferences.lyrics ? <LyricsPlan {...props} /> : <LyricsOffer {...props} />}
        {shown.length > 0 ? (
          <TrackList
            tracks={shown}
            planned={overview.preferences.lyrics}
            selected={selected}
            writing={overview.progress.activity === 'lyrics' ? overview.progress.track : null}
            select={(id) => {
              setSettings(false);
              setSelected(id === selected ? null : id);
            }}
          />
        ) : (
          <p className="nothing">
            {tracks.length === 0 ? 'No music found in your folders yet.' : 'No track fits your search.'}
          </p>
        )}
      </section>
      {settings && <Settings {...props} add={add} />}
      {track && (
        <LyricsEditor key={track.id} track={track} overview={overview} close={() => setSelected(null)} />
      )}
    </div>
  );
}

/** Lower case without accents, so "Trypdo" finds "Trypdø" too. */
function plain(text: string): string {
  return text
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .toLowerCase()
    .replaceAll('ø', 'o')
    .replaceAll('ß', 'ss')
    .trim();
}

function LyricsOffer({ overview, change, attempt }: ViewProps) {
  const { preferences, modelsInstalled, modelsBytes } = overview;
  const start = () => {
    const next = { ...preferences, lyrics: true };
    change({ preferences: next });
    attempt(api.prefer(next));
  };
  return (
    <div className="offer">
      <p>
        <strong>Lyrics are not being written yet.</strong> Speech models on this computer listen to the vocals
        of every track.
        {!modelsInstalled && ` They have to be downloaded once (${gigabytes(modelsBytes)}).`}
      </p>
      <button className="main" onClick={start}>
        {modelsInstalled ? 'Write lyrics' : 'Download and write lyrics'}
      </button>
    </div>
  );
}

/** Says what will happen until the first lyrics are there. */
function LyricsPlan({ overview, tracks }: ViewProps) {
  if (tracks.length === 0 || tracks.some((track) => !isWaiting(track) && track.problem === null)) return null;
  return (
    <div className="offer">
      <p>
        <strong>Your lyrics are on the way.</strong> Lyrical first learns how your tracks sound
        {!overview.modelsInstalled && ` and downloads the speech models (${gigabytes(overview.modelsBytes)})`}
        . Then it writes one track after the other, which can take a minute or more each. You can close
        Lyrical at any time, it carries on later. If you need a track sooner, open it and press “Write
        lyrics”.
      </p>
    </div>
  );
}

const ROW = 56;

/** Only draws the rows in view, so large libraries scroll smoothly. */
function TrackList(props: {
  tracks: Track[];
  selected: number | null;
  writing: number | null;
  /** Whether every track gets lyrics by itself. */
  planned: boolean;
  select: (id: number) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ top: 0, height: 800 });
  useEffect(() => {
    const element = box.current!;
    const measure = () => setView({ top: element.scrollTop, height: element.clientHeight });
    const size = new ResizeObserver(measure);
    size.observe(element);
    element.addEventListener('scroll', measure, { passive: true });
    return () => {
      size.disconnect();
      element.removeEventListener('scroll', measure);
    };
  }, []);
  const first = Math.max(0, Math.floor(view.top / ROW) - 6);
  const last = Math.min(props.tracks.length, Math.ceil((view.top + view.height) / ROW) + 6);
  return (
    <div className="rows" ref={box}>
      <ul style={{ height: props.tracks.length * ROW }}>
        {props.tracks.slice(first, last).map((track, i) => (
          <li key={track.id} style={{ top: (first + i) * ROW }}>
            <button aria-pressed={track.id === props.selected} onClick={() => props.select(track.id)}>
              <Art track={track} />
              <span className="name">
                <strong>{track.title}</strong>
                <span>{track.artist}</span>
              </span>
              <span className="status" data-tone={tone(track)}>
                {track.id === props.writing ? 'Writing' : status(track, props.planned)}
              </span>
              <span className="time">{track.seconds > 0 ? clock(track.seconds) : ''}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

function status(track: Track, planned: boolean): string {
  if (track.problem) return 'Can’t be read';
  if (!track.recognizable && !planned) return 'New';
  switch (track.lyrics) {
    case 'waiting':
      return planned ? 'Lyrics to come' : 'Lyrics not written';
    case 'empty':
      return 'No clear vocals';
    case 'failed':
      return 'Lyrics failed';
    default: {
      const lines = count(track.lines, 'line', 'lines');
      if (track.lyrics === 'edited') return `${lines}, edited`;
      return track.unsure > 0 ? `${lines}, ${track.unsure} to check` : lines;
    }
  }
}

function tone(track: Track): string {
  if (track.problem || track.lyrics === 'failed') return 'bad';
  return track.lines > 0 ? 'good' : 'quiet';
}

function Settings({ overview, change, attempt, add }: ViewProps & { add: () => void }) {
  const { preferences, folders } = overview;
  const set = (part: Partial<Preferences>) => {
    const next = { ...preferences, ...part };
    change({ preferences: next });
    attempt(api.prefer(next));
  };
  return (
    <aside className="panel">
      <h2>Music folders</h2>
      <ul className="folders">
        {folders.map((folder) => (
          <li key={folder}>
            <span>{folder}</span>
            <button
              className="quiet"
              aria-label={`Remove ${folder}`}
              onClick={() => attempt(api.removeFolder(folder).then((left) => change({ folders: left })))}
            >
              Remove
            </button>
          </li>
        ))}
      </ul>
      <p className="hint">Removing a folder keeps its lyrics, in case you add it again.</p>
      <div className="actions">
        <button onClick={add}>Add a folder</button>
        <button onClick={() => attempt(api.scan())}>Look for new music</button>
      </div>
      <h2>Lyrics</h2>
      <label className="check">
        <input
          type="checkbox"
          checked={preferences.lyrics}
          onChange={(e) => set({ lyrics: e.target.checked })}
        />
        <span>
          Write lyrics for every track
          <small>
            Speech models on this computer listen to the vocals.
            {!overview.modelsInstalled && ` Downloads ${gigabytes(overview.modelsBytes)} once.`}
          </small>
        </span>
      </label>
      <label className="check">
        <input
          type="checkbox"
          checked={preferences.online}
          onChange={(e) => set({ online: e.target.checked })}
        />
        <span>
          Compare with published lyrics
          <small>
            Sends title and artist to lrclib.net, or the file name if the title tag is missing. The text is
            only used where it matches what is sung in your file.
          </small>
        </span>
      </label>
      <label className="check">
        <input
          type="checkbox"
          checked={preferences.restWhileLive}
          onChange={(e) => set({ restWhileLive: e.target.checked })}
        />
        <span>
          Wait during a set
          <small>Keeps the computer free for your DJ software.</small>
        </span>
      </label>
      <label className="check">
        <input
          type="checkbox"
          checked={preferences.processorOnly}
          onChange={(e) => set({ processorOnly: e.target.checked })}
        />
        <span>
          Don’t use the graphics card
          <small>Much slower. Only needed if writing lyrics fails.</small>
        </span>
      </label>
      <p className="hint">Lyrical {overview.version}</p>
    </aside>
  );
}
