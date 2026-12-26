import { api } from '../shared/api';
import type { Progress, Track } from '../shared/types';
import { about, count, gigabytes } from '../shared/words';
import type { ViewProps } from './App';

/** One line at the bottom that says what happens in the background. */
export function ProgressBar({ overview, tracks, change, attempt }: ViewProps) {
  const { progress, paused } = overview;
  const text = describe(progress, tracks);
  if (!text) return null;
  const working = progress.activity === 'listening' || progress.activity === 'downloading';
  const share = working ? progress.done / Math.max(progress.total, 1) : progress.part;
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

function describe(progress: Progress, tracks: Track[]): string | null {
  const { done, total } = progress;
  switch (progress.activity) {
    case 'scanning':
      return 'Looking for music';
    case 'listening':
      return `Learning how your tracks sound: ${done} of ${total}`;
    case 'downloading':
      return `Downloading the speech models: ${gigabytes(done)} of ${gigabytes(total)}`;
    case 'lyrics': {
      const track = tracks.find((t) => t.id === progress.track);
      const more = total > 1 ? `, ${count(total - 1, 'track', 'tracks')} after that` : '';
      return `Writing the lyrics of ${track?.title ?? 'a track'}${more}`;
    }
    case 'paused':
      return 'Paused';
    case 'resting':
      return 'New lyrics wait until the set is over';
    default:
      return progress.problem && `Lyrics are on hold: ${progress.problem}`;
  }
}
