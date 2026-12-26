import { api } from '../shared/api';
import type { Overview, Track } from '../shared/types';
import { about, gigabytes } from '../shared/words';
import type { ViewProps } from './App';

/** One line at the bottom that says what happens in the background. */
export function ProgressBar({ overview, tracks, change, attempt }: ViewProps) {
  const { progress, paused } = overview;
  const text = describe(overview, tracks);
  if (!text) return null;
  const working = progress.activity === 'listening' || progress.activity === 'downloading';
  const share = (progress.done + progress.part) / Math.max(progress.total, 1);
  const pausable = working || progress.activity === 'lyrics' || paused;
  return (
    <footer className="progress">
      {(working || progress.activity === 'lyrics') && <progress value={share} aria-label={text} />}
      <p role="status">
        {text}
        {progress.secondsLeft !== null && progress.activity !== 'paused' && (
          <span>, {about(progress.secondsLeft)} left</span>
        )}
      </p>
      {pausable && (
        <button
          className="quiet"
          onClick={() => {
            change({ paused: !paused });
            attempt(api.pause(!paused));
          }}
        >
          {paused ? 'Resume' : 'Pause'}
        </button>
      )}
    </footer>
  );
}

function describe({ progress, preferences }: Overview, tracks: Track[]): string | null {
  const { done, total } = progress;
  switch (progress.activity) {
    case 'scanning':
      return 'Looking for music';
    case 'listening':
      return `Learning how your tracks sound${preferences.lyrics ? ', lyrics come next' : ''}: ${done} of ${total}`;
    case 'downloading':
      return `Downloading the speech models: ${gigabytes(done)} of ${gigabytes(total)}`;
    case 'lyrics': {
      const track = tracks.find((t) => t.id === progress.track);
      const title = track?.title ?? 'a track';
      return total > 1
        ? `Writing lyrics, ${done} of ${total} tracks done: ${title}`
        : `Writing the lyrics of ${title}`;
    }
    case 'paused':
      return 'Paused';
    case 'resting':
      return 'New lyrics wait until the set is over';
    default:
      return progress.problem && `Lyrics are on hold: ${progress.problem}`;
  }
}
