/** Reads the published releases from GitHub while the site is built. */
export interface Download {
  name: string;
  url: string;
  size: number;
}

export interface Platform {
  id: 'windows' | 'macos' | 'linux';
  name: string;
  files: { label: string; note: string; file: Download }[];
}

export interface Release {
  version: string;
  date: Date;
  url: string;
  platforms: Platform[];
  checksums: Download | undefined;
}

interface ApiRelease {
  tag_name: string;
  html_url: string;
  draft: boolean;
  prerelease: boolean;
  published_at: string;
  assets: { name: string; browser_download_url: string; size: number }[];
}

const KINDS: { test: RegExp; platform: Platform['id']; label: string; note: string }[] = [
  { test: /setup\.exe$/i, platform: 'windows', label: 'Installer (.exe)', note: 'Right for most people' },
  { test: /\.msi$/i, platform: 'windows', label: 'MSI package', note: 'For managed computers' },
  { test: /\.dmg$/i, platform: 'macos', label: 'Disk image (.dmg)', note: 'Apple silicon, macOS 14.6 or newer' },
  { test: /\.AppImage$/i, platform: 'linux', label: 'AppImage', note: 'For any distribution with glibc 2.38 or newer' },
  { test: /\.deb$/i, platform: 'linux', label: 'Debian package (.deb)', note: 'For Ubuntu 24.04, Debian 13 or newer' },
];

const NAMES = { windows: 'Windows', macos: 'macOS', linux: 'Linux' } as const;

export function describe(release: ApiRelease): Release {
  const assets = release.assets.map((a) => ({ name: a.name, url: a.browser_download_url, size: a.size }));
  const platforms = (Object.keys(NAMES) as Platform['id'][]).map((id) => ({
    id,
    name: NAMES[id],
    files: KINDS.filter((kind) => kind.platform === id).flatMap(({ test, label, note }) =>
      assets.filter((file) => test.test(file.name)).map((file) => ({ label, note, file })),
    ),
  }));
  return {
    version: release.tag_name.replace(/^v/, ''),
    date: new Date(release.published_at),
    url: release.html_url,
    platforms: platforms.filter((p) => p.files.length > 0),
    checksums: assets.find((a) => a.name === 'SHA256SUMS.txt'),
  };
}

/** The newest release, or null when nothing has been released yet. */
export function latestRelease(): Promise<Release | null> {
  return (cached ??= fetchLatest());
}

let cached: Promise<Release | null> | undefined;

async function fetchLatest(): Promise<Release | null> {
  const token = process.env.GITHUB_TOKEN;
  const response = await fetch('https://api.github.com/repos/DavidNiessen/lyrical/releases?per_page=20', {
    headers: { accept: 'application/vnd.github+json', ...(token && { authorization: `Bearer ${token}` }) },
  }).catch((error: unknown) => {
    // Offline work on the site should not need GitHub. A deploy does.
    if (process.env.CI) throw error;
    return null;
  });
  if (!response?.ok) {
    if (process.env.CI) throw new Error(`GitHub answered ${response?.status} when asked for releases`);
    console.warn('Could not read releases from GitHub, building the page without them.');
    return null;
  }
  const releases = (await response.json()) as ApiRelease[];
  const newest = releases.find((r) => !r.draft && !r.prerelease && r.assets.length > 0);
  return newest ? describe(newest) : null;
}
