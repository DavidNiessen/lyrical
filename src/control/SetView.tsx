import { useEffect, useRef, useState } from 'react';
import { api, on } from '../shared/api';
import type { Deck, Display, Look, Source } from '../shared/types';
import { Stage } from '../stage/stage';
import { clock } from '../shared/words';
import type { ViewProps } from './App';
import { Art } from './Art';

export function SetView(props: ViewProps) {
  const { overview, tracks } = props;
  const ready = tracks.some((track) => track.recognizable);
  return (
    <div className="set">
      <div className="show">
        <Preview />
        <Decks {...props} />
      </div>
      <aside>
        {!ready && (
          <p className="hint">Add a music folder in the library first, so Lyrical knows your tracks.</p>
        )}
        <SoundSource {...props} ready={ready} />
        <Screen {...props} />
        <LookPanel key={overview.version} {...props} />
      </aside>
    </div>
  );
}

function Preview() {
  const box = useRef<HTMLDivElement>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    try {
      const stage = new Stage(box.current!);
      return () => stage.destroy();
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  }, []);
  return problem ? (
    <p className="problem">{problem}</p>
  ) : (
    <div className="preview" ref={box} role="img" aria-label="Preview of the stage" />
  );
}

function Decks({ overview, tracks }: ViewProps) {
  const [decks, setDecks] = useState<Deck[]>([]);
  useEffect(() => on('decks', (report) => setDecks(report.decks)), []);
  const live = overview.state.state !== 'off';
  if (!live) return <p className="decks idle">Start listening to see which tracks Lyrical hears.</p>;
  const known = decks
    .map((deck) => ({ deck, track: tracks.find((track) => track.id === deck.track) }))
    .toSorted((a, b) => a.deck.track - b.deck.track);
  if (known.length === 0) return <p className="decks idle">No track from your library recognised yet.</p>;
  return (
    <ul className="decks">
      {known.map(
        ({ deck, track }) =>
          track && (
            <li key={deck.run}>
              <Art track={track} />
              <div>
                <strong>{track.title}</strong>
                <span>{track.artist}</span>
              </div>
              <span className="time">
                {clock(deck.position)} of {clock(track.seconds)}
              </span>
              <span className="time">
                {deck.rate >= 1 ? '+' : '−'}
                {Math.abs((deck.rate - 1) * 100).toFixed(1)} %
              </span>
              <meter value={deck.presence} aria-label="Share of the mix" />
            </li>
          ),
      )}
    </ul>
  );
}

function SoundSource({ overview, change, attempt, ready }: ViewProps & { ready: boolean }) {
  const [sources, setSources] = useState<Source[]>([]);
  const [failure, setFailure] = useState<string | null>(null);
  const { choice, state } = overview;
  const live = state.state !== 'off';
  const load = () =>
    void api
      .sources()
      .then((found) => {
        setSources(found);
        setFailure(null);
      })
      .catch((error) => setFailure(String(error)));
  useEffect(load, []);

  const chosen = sources.find((source) => (choice.source ? source.id === choice.source : source.isDefault));
  const pairs = Math.floor((chosen?.channels ?? 2) / 2);
  const choose = (next: typeof choice) => {
    change({ choice: next });
    attempt(api.chooseSource(next));
  };
  const group = (kind: Source['kind']) =>
    sources
      .filter((source) => source.kind === kind)
      .map((source) => (
        <option key={source.id} value={source.id}>
          {source.name}
        </option>
      ));
  const playback = group('playback');
  const inputs = group('input');
  return (
    <section>
      <h2>Sound</h2>
      <label>
        Listen to
        <select
          value={choice.source ?? ''}
          onFocus={load}
          onChange={(event) => choose({ source: event.target.value || null, pair: 0 })}
        >
          <option value="">{playback.length > 0 ? 'What this computer plays' : 'The default input'}</option>
          {playback.length > 0 && <optgroup label="Outputs of this computer">{playback}</optgroup>}
          {inputs.length > 0 && <optgroup label="Inputs">{inputs}</optgroup>}
          {choice.source && !chosen && <option value={choice.source}>Not connected</option>}
        </select>
      </label>
      {pairs > 1 && (
        <label>
          Channels with the mix
          <select
            value={choice.pair}
            onChange={(event) => choose({ ...choice, pair: Number(event.target.value) })}
          >
            {Array.from({ length: pairs }, (_, pair) => (
              <option key={pair} value={pair}>
                {pair * 2 + 1} and {pair * 2 + 2}
              </option>
            ))}
          </select>
        </label>
      )}
      <Meter live={live} />
      {failure && <p className="hint">{failure}</p>}
      {state.state === 'waiting' && <p className="hint">{state.problem}. Trying again.</p>}
      <button
        className={live ? '' : 'main'}
        disabled={!ready && !live}
        onClick={() => attempt(live ? api.endSet() : api.startSet())}
      >
        {live ? 'Stop listening' : 'Start listening'}
      </button>
    </section>
  );
}

function Meter({ live }: { live: boolean }) {
  const bar = useRef<HTMLDivElement>(null);
  const [silent, setSilent] = useState(false);
  useEffect(() => {
    if (!live) return;
    let quietSince = performance.now();
    const stop = on('levels', ({ peak }) => {
      const decibels = 20 * Math.log10(Math.max(peak, 1e-5));
      bar.current?.style.setProperty('--level', String(Math.min(Math.max(1 + decibels / 60, 0), 1)));
      if (decibels > -55) quietSince = performance.now();
      setSilent(performance.now() - quietSince > 4_000);
    });
    return () => {
      stop();
      setSilent(false);
    };
  }, [live]);
  return (
    <>
      <div className="level" ref={bar} data-live={live} aria-hidden="true" />
      {silent && <p className="hint">No sound arrives here. Check the source and its volume.</p>}
    </>
  );
}

function Screen({ overview, attempt }: ViewProps) {
  const [displays, setDisplays] = useState<Display[]>([]);
  const [chosen, setChosen] = useState<string | null>(null);
  const load = () => void api.displays().then(setDisplays);
  useEffect(load, []);
  const open = overview.stage !== null;
  const target =
    displays.find((d) => d.id === (chosen ?? overview.stage)) ??
    displays.find((d) => !d.inUse) ??
    displays[0];
  return (
    <section>
      <h2>Stage</h2>
      <label>
        Show on
        <select
          value={target?.id ?? ''}
          onFocus={load}
          onChange={(event) => {
            setChosen(event.target.value);
            if (open) attempt(api.openStage(event.target.value));
          }}
        >
          {displays.map((display, i) => (
            <option key={display.id} value={display.id}>
              Display {i + 1}, {display.width} × {display.height}
              {display.inUse ? ' (this one)' : ''}
            </option>
          ))}
        </select>
      </label>
      {target?.inUse && !open && (
        <p className="hint">This covers the control window. Press Esc to come back.</p>
      )}
      <button onClick={() => attempt(open ? api.closeStage() : api.openStage(target?.id ?? null))}>
        {open ? 'Close stage' : 'Open stage'}
      </button>
    </section>
  );
}

function LookPanel({ overview, change, attempt }: ViewProps) {
  const { look } = overview;
  const set = (part: Partial<Look>) => {
    const next = { ...look, ...part };
    change({ look: next });
    attempt(api.setLook(next));
  };
  const milliseconds = Math.round(look.ahead * 1000);
  return (
    <section>
      <h2>Look</h2>
      <Slider
        label="Size of the lyrics"
        value={look.size}
        from={0.6}
        to={1.5}
        set={(size) => set({ size })}
      />
      <Slider label="Brightness" value={look.light} from={0.4} to={1.4} set={(light) => set({ light })} />
      <Slider
        label="Movement with the music"
        value={look.movement}
        from={0}
        to={1}
        set={(movement) => set({ movement })}
      />
      <Slider
        label="Timing"
        value={look.ahead}
        from={-0.5}
        to={0.5}
        step={0.01}
        note={
          milliseconds === 0
            ? 'in time'
            : `${Math.abs(milliseconds)} ms ${milliseconds > 0 ? 'earlier' : 'later'}`
        }
        set={(ahead) => set({ ahead })}
      />
      <label className="check">
        <input type="checkbox" checked={look.titles} onChange={(e) => set({ titles: e.target.checked })} />
        Show title and artist of a new track
      </label>
    </section>
  );
}

function Slider(props: {
  label: string;
  value: number;
  from: number;
  to: number;
  step?: number;
  note?: string;
  set: (value: number) => void;
}) {
  const share = (props.value - props.from) / (props.to - props.from);
  return (
    <label className="slider">
      <span>
        {props.label}
        {props.note && <output>{props.note}</output>}
      </span>
      <input
        type="range"
        min={props.from}
        max={props.to}
        step={props.step ?? 0.05}
        value={props.value}
        style={{ '--share': `${share * 100}%` } as React.CSSProperties}
        onChange={(event) => props.set(Number(event.target.value))}
      />
    </label>
  );
}
