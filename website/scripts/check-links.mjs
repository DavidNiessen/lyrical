// Checks that every internal link, file and #anchor in the built site exists.
import { existsSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';

const base = '/lyrical/';
const dist = new URL('../dist/', import.meta.url).pathname;
const pages = (await readdir(dist, { recursive: true })).filter((f) => f.endsWith('.html'));
const html = new Map();
for (const page of pages) html.set(page, await readFile(join(dist, page), 'utf8'));

const problems = [];
let count = 0;
for (const [page, text] of html) {
  const address = new URL(base + page.replace(/index\.html$/, ''), 'https://site.invalid');
  for (const [, raw] of text.matchAll(/\s(?:href|src)="([^"]*)"/g)) {
    const url = new URL(raw.replaceAll('&amp;', '&'), address);
    if (url.origin !== address.origin) continue;
    count++;
    const inside = decodeURIComponent(url.pathname);
    const file = inside.slice(base.length) + (inside.endsWith('/') ? 'index.html' : '');
    if (!inside.startsWith(base) || !existsSync(join(dist, file))) {
      problems.push(`${page}: ${raw} does not exist`);
    } else if (url.hash && !html.get(file)?.includes(`id="${decodeURIComponent(url.hash.slice(1))}"`)) {
      problems.push(`${page}: ${raw} points to a missing section`);
    }
  }
}
if (problems.length) {
  console.error(problems.join('\n'));
  process.exit(1);
}
console.log(`${count} internal links on ${pages.length} pages are fine.`);
