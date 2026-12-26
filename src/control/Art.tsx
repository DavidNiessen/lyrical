import { useEffect, useState } from 'react';
import { api } from '../shared/api';
import type { Track } from '../shared/types';

/** Covers seen lately, so scrolling back does not load them again. */
const KEPT = 160;
const urls = new Map<number, Promise<string | null>>();

function find(id: number): Promise<string | null> {
  const known = urls.get(id);
  if (known) {
    urls.delete(id);
    urls.set(id, known);
    return known;
  }
  const url = api.cover(id).then((blob) => blob && URL.createObjectURL(blob));
  urls.set(id, url);
  if (urls.size > KEPT) {
    const [oldest, gone] = urls.entries().next().value!;
    urls.delete(oldest);
    void gone.then((old) => old && URL.revokeObjectURL(old));
  }
  return url;
}

export function Art({ track }: { track: Track }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!track.hasCover) return;
    let current = true;
    void find(track.id).then((found) => current && setUrl(found));
    return () => {
      current = false;
      setUrl(null);
    };
  }, [track.id, track.hasCover]);
  const [first, second] = track.palette.colors.map((color) => `rgb(${color.join(' ')})`);
  return (
    <span
      className="art"
      style={{
        backgroundImage: url ? `url(${url})` : `linear-gradient(135deg, ${first}, ${second ?? first})`,
      }}
    />
  );
}
