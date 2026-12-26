// Renders the sleeve artwork in art/ to the images the site loads.
// Run it after changing an SVG: node scripts/render-covers.mjs
// Needs Playwright with Chromium, which is not a dependency of the site.
import { createRequire } from 'node:module';
import { readdir, readFile, writeFile } from 'node:fs/promises';
import { basename, join } from 'node:path';
import sharp from 'sharp';

const { chromium } = createRequire(import.meta.url)('playwright');
const art = new URL('../art/', import.meta.url).pathname;
const out = new URL('../public/covers/', import.meta.url).pathname;

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 800, height: 800 } });
for (const file of (await readdir(art)).filter((f) => f.endsWith('.svg'))) {
  await page.setContent(`<style>body{margin:0}</style>${await readFile(join(art, file), 'utf8')}`);
  const png = await page.screenshot();
  await writeFile(
    join(out, `${basename(file, '.svg')}.webp`),
    await sharp(png).resize(512).webp({ quality: 80 }).toBuffer(),
  );
}
await browser.close();
