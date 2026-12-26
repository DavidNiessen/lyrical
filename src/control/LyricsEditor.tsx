import { useEffect, useRef, useState } from 'react';
import { api } from '../shared/api';
import type { Line, Lyrics, Overview, Track } from '../shared/types';
import { clock } from '../shared/words';
import { Art } from './Art';

const text = (line: Line) => line.words.map((word) => word.text).join(' ');
const start = (line: Line) => line.words[0]?.start ?? 0;
const end = (line: Line) => line.words.at(-1)?.end ?? 0;

export function LyricsEditor(props: { track: Track; overview: Overview; close: () => void }) {
  const { track, overview, close } = props;
  const [lyrics, setLyrics] = useState<Lyrics | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  /** The track waits for its turn after a click on "Write lyrics". */
  const [queued, setQueued] = useState(false);
  const live = overview.state.state !== 'off';
  const writing = overview.progress.activity === 'lyrics' && overview.progress.track === track.id;
  const player = usePlayer(track.id);

  // Changes made here come back as "edited" and don't need loading again.
  useEffect(() => {
    if (track.lyrics !== 'edited' || !lyrics) void api.lyrics(track.id).then(setLyrics);
  }, [track.id, track.lyrics]);

  // Once it is being written, the progress bar takes over.
  useEffect(() => {
    if (writing) setQueued(false);
  }, [writing]);

  const fail = (error: unknown) => setProblem(String(error));
  const save = (lines: Line[]) => {
    const next = { ...(lyrics ?? { language: null, reference: null }), lines };
    setLyrics(next);
    setProblem(null);
    void api.saveLyrics(track.id, next).catch(fail);
  };
  const replace = (index: number, line: Line | null) => {
    const lines = [...(lyrics?.lines ?? [])];
    lines.splice(index, 1, ...(line ? [line] : []));
    save(lines);
  };
  const rewrite = async (index: number, words: string) => {
    const line = lyrics!.lines[index]!;
    if (words.trim() === '') return replace(index, null);
    if (words.trim() === text(line)) return;
    try {
      replace(index, await api.retime(track.id, start(line), end(line), words));
    } catch (error) {
      fail(error);
    }
  };
  const again = () => {
    setAsking(false);
    setQueued(true);
    void api.prepareLyrics(track.id).catch((error) => {
      setQueued(false);
      fail(error);
    });
  };

  const lines = lyrics?.lines ?? [];
  const canWrite = track.recognizable && (overview.modelsInstalled || overview.preferences.lyrics);
  return (
    <aside className="panel editor">
      <header>
        <Art track={track} />
        <div>
          <h2>{track.title}</h2>
          <p>{track.artist}</p>
        </div>
        <button className="quiet" onClick={close}>
          Close
        </button>
      </header>
      {track.problem && <p className="problem">This file can’t be read: {track.problem}</p>}
      {problem && <p className="problem">{problem}</p>}
      {lyrics?.reference && (
        <p className="hint">
          Follows the published text of “{lyrics.reference.title}” by {lyrics.reference.artist} where it
          matches this file.
        </p>
      )}
      <div className="actions">
        {asking ? (
          <>
            <p>This replaces your changes.</p>
            <button className="danger" onClick={again}>
              Write again
            </button>
            <button onClick={() => setAsking(false)}>Keep them</button>
          </>
        ) : (
          <>
            {canWrite && (
              <button
                disabled={writing || queued}
                onClick={() => (track.lyrics === 'edited' ? setAsking(true) : again())}
              >
                {writing
                  ? 'Writing'
                  : queued
                    ? 'Waiting for its turn'
                    : lines.length > 0
                      ? 'Write again'
                      : 'Write lyrics'}
              </button>
            )}
            <button className="quiet" onClick={() => void api.showFile(track.id).catch(fail)}>
              Show file
            </button>
          </>
        )}
      </div>
      {lines.length === 0 && !writing && (
        <p className="nothing">
          {track.lyrics === 'empty'
            ? 'No clear vocals were found in this track.'
            : track.lyrics === 'waiting' && overview.preferences.lyrics
              ? 'The lyrics are still to come. Press “Write lyrics” to put this track first.'
              : 'There are no lyrics yet.'}
        </p>
      )}
      <ol>
        {lines.map((line, i) => (
          <li key={`${start(line)}-${i}`} data-hidden={line.hidden}>
            <button
              className="stamp"
              disabled={live}
              title={live ? 'Not while you are listening to a set' : 'Play this line'}
              aria-label={`Play the line at ${clock(start(line))}`}
              aria-pressed={player.playing === i}
              onClick={() => player.play(i, start(line), end(line))}
            >
              {clock(start(line))}
            </button>
            <LineField line={line} change={(words) => void rewrite(i, words)} />
            <button className="quiet" onClick={() => replace(i, { ...line, hidden: !line.hidden })}>
              {line.hidden ? 'Show' : 'Hide'}
            </button>
          </li>
        ))}
      </ol>
      {lines.some((line) => line.hidden) && (
        <p className="hint">Faded lines are not on the stage, because Lyrical was not sure about them.</p>
      )}
    </aside>
  );
}

/** One line of text. Leaving the field saves it and times the words again. */
function LineField({ line, change }: { line: Line; change: (words: string) => void }) {
  const [value, setValue] = useState(text(line));
  useEffect(() => setValue(text(line)), [line]);
  return (
    <input
      value={value}
      aria-label={`Line at ${clock(start(line))}`}
      onChange={(event) => setValue(event.target.value)}
      onBlur={() => change(value)}
      onKeyDown={(event) => {
        if (event.key === 'Enter') event.currentTarget.blur();
        if (event.key === 'Escape') setValue(text(line));
      }}
    />
  );
}

/** Plays short parts of a track. */
function usePlayer(id: number) {
  const audio = useRef<HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState<number | null>(null);
  const stop = () => {
    if (audio.current) {
      audio.current.pause();
      URL.revokeObjectURL(audio.current.src);
      audio.current = null;
    }
    setPlaying(null);
  };
  useEffect(() => stop, []);
  const play = async (index: number, from: number, to: number) => {
    stop();
    if (playing === index) return;
    setPlaying(index);
    const url = URL.createObjectURL(await api.excerpt(id, from - 0.4, to + 0.4));
    const element = new Audio(url);
    audio.current = element;
    element.onended = stop;
    await element.play().catch(stop);
  };
  return { playing, play: (...args: Parameters<typeof play>) => void play(...args).catch(() => stop()) };
}
