import assert from 'node:assert/strict';
import { test } from 'node:test';
import { describe } from '../src/lib/releases.ts';

const asset = (name: string) => ({ name, browser_download_url: `https://example.com/${name}`, size: 9_400_000 });

const release = (names: string[]) =>
  describe({
    tag_name: 'v0.2.0',
    html_url: 'https://example.com/v0.2.0',
    draft: false,
    prerelease: false,
    published_at: '2027-01-02T10:00:00Z',
    assets: names.map(asset),
  });

test('sorts the files Tauri builds by platform', () => {
  const { version, platforms, checksums } = release([
    'Lyrical_0.2.0_aarch64.dmg',
    'Lyrical_0.2.0_amd64.AppImage',
    'Lyrical_0.2.0_amd64.deb',
    'Lyrical_0.2.0_x64-setup.exe',
    'Lyrical_0.2.0_x64.dmg',
    'Lyrical_0.2.0_x64_en-US.msi',
    'SHA256SUMS.txt',
  ]);
  assert.equal(version, '0.2.0');
  assert.equal(checksums?.name, 'SHA256SUMS.txt');
  assert.deepEqual(
    platforms.map((p) => [p.name, p.files.map((f) => f.label)]),
    [
      ['Windows', ['Installer (.exe)', 'MSI package']],
      ['macOS', ['Apple silicon (.dmg)', 'Intel (.dmg)']],
      ['Linux', ['AppImage', 'Debian package (.deb)']],
    ],
  );
});

test('leaves out platforms without files', () => {
  assert.deepEqual(
    release(['Lyrical_0.2.0_x64-setup.exe']).platforms.map((p) => p.id),
    ['windows'],
  );
});
