import { useEffect, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, on } from '../shared/api';
import type { Overview, Track } from '../shared/types';
import { LibraryView } from './LibraryView';
import { ProgressBar } from './ProgressBar';
import { SetView } from './SetView';

type View = 'set' | 'library';

export function App() {
  const [overview, setOverview] = useState<Overview | null>(null);
  const [tracks, setTracks] = useState<Track[] | null>(null);
  const [view, setView] = useState<View>('library');
  const [problem, setProblem] = useState<string | null>(null);
  const [leaving, setLeaving] = useState(false);

  /** Runs a request and shows what went wrong, if anything did. */
  const attempt = (work: Promise<unknown>) => {
    setProblem(null);
    void work.catch((error) => setProblem(String(error)));
  };
  const change = (part: Partial<Overview>) => setOverview((now) => now && { ...now, ...part });

  useEffect(() => {
    const reload = () => void api.tracks().then(setTracks);
    const endings = [
      on('progress', (progress) =>
        // Lyrics are only written once the models are there.
        change(progress.activity === 'lyrics' ? { progress, modelsInstalled: true } : { progress }),
      ),
      on('state', (state) => change({ state })),
      on('stage', (stage) => change({ stage })),
      on('tracks', reload),
      on('track', (track) =>
        setTracks((all) => all && all.map((other) => (other.id === track.id ? track : other))),
      ),
    ];
    void api.overview().then((loaded) => {
      setOverview(loaded);
      if (loaded.folders.length > 0) setView('set');
    });
    reload();
    return () => endings.forEach((end) => end());
  }, []);

  const live = overview !== null && overview.state.state !== 'off';
  useEffect(() => {
    // Closing this window ends the show, so ask first while one is running.
    const stop = getCurrentWindow().onCloseRequested((event) => {
      if (!live) return;
      event.preventDefault();
      setLeaving(true);
    });
    return () => void stop.then((end) => end());
  }, [live]);

  if (!overview || !tracks) return null;
  return (
    <>
      <header className="top">
        <nav aria-label="Views">
          <button aria-current={view === 'set' ? 'page' : undefined} onClick={() => setView('set')}>
            Set
          </button>
          <button aria-current={view === 'library' ? 'page' : undefined} onClick={() => setView('library')}>
            Library
          </button>
        </nav>
        {live && (
          <p className="on-air" role="status">
            {overview.state.state === 'waiting' ? 'Waiting for sound source' : 'Listening'}
          </p>
        )}
      </header>
      {problem && (
        <p className="problem" role="alert">
          {problem}
          <button className="quiet" onClick={() => setProblem(null)}>
            Close
          </button>
        </p>
      )}
      <main>
        {view === 'set' ? (
          <SetView overview={overview} tracks={tracks} change={change} attempt={attempt} />
        ) : (
          <LibraryView overview={overview} tracks={tracks} change={change} attempt={attempt} />
        )}
      </main>
      <ProgressBar overview={overview} tracks={tracks} change={change} attempt={attempt} />
      {leaving && (
        <dialog
          ref={(dialog) => void (dialog && !dialog.open && dialog.showModal())}
          onClose={() => setLeaving(false)}
        >
          <h2>End the set?</h2>
          <p>Lyrical is still listening. Closing it also turns off the stage.</p>
          <form method="dialog">
            <button>Keep playing</button>
            <button className="danger" onClick={() => void getCurrentWindow().destroy()}>
              End set and close
            </button>
          </form>
        </dialog>
      )}
    </>
  );
}

export interface ViewProps {
  overview: Overview;
  tracks: Track[];
  change: (part: Partial<Overview>) => void;
  attempt: (work: Promise<unknown>) => void;
}
