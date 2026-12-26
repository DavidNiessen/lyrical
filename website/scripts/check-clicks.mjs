/**
 * Clicks through the built site like a visitor and fails when something lies
 * over a link or control. Needs Chrome, or CHROME_PATH with another Chromium.
 */
import { readdirSync } from 'node:fs';
import { preview } from 'astro';
import { chromium } from 'playwright-core';

const root = new URL('..', import.meta.url);
const base = '/lyrical/';
const sizes = [
  { width: 1920, height: 1080 },
  { width: 1280, height: 720 },
  { width: 820, height: 1180 },
  { width: 390, height: 844 },
];
const pages = readdirSync(new URL('dist/', root), { recursive: true })
  .map((file) => String(file).replaceAll('\\', '/'))
  .filter((file) => file.endsWith('.html'))
  .map((file) => base + file.replace(/index\.html$/, ''))
  .sort();

/** Runs in the page: links and controls that something else covers. */
function findCovered() {
  const covered = [];
  let tested = 0;
  for (const element of document.querySelectorAll('a[href], button, summary, label, input, select')) {
    const seen = element.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    // These two are for the keyboard and screen readers only.
    if (!seen || element.matches('.skip, .hidden-label')) continue;
    element.scrollIntoView({ block: 'center', behavior: 'instant' });
    tested++;
    // A link that wraps has a box for every line.
    for (const box of element.getClientRects()) {
      for (const part of [0.1, 0.5, 0.9]) {
        const top = document.elementFromPoint(box.left + box.width * part, box.top + box.height / 2);
        if (top && element.contains(top)) continue;
        const name = element.textContent.trim() || element.id;
        const by = top ? top.tagName.toLowerCase() + (top.id && `#${top.id}`) : 'nothing';
        covered.push(`"${name}" is covered by ${by}`);
        break;
      }
    }
  }
  scrollTo({ top: 0, behavior: 'instant' });
  return { covered, tested };
}

const server = await preview({ root: root.pathname, server: { port: 4391 }, logLevel: 'error' });
const origin = `http://localhost:${server.port}`;
const browser = await chromium.launch(
  process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : { channel: 'chrome' },
);
const problems = new Set();
let total = 0;
try {
  for (const viewport of sizes) {
    for (const reducedMotion of ['no-preference', 'reduce']) {
      const context = await browser.newContext({ viewport, reducedMotion });
      const page = await context.newPage();
      for (const path of pages) {
        const where = `${path} at ${viewport.width}×${viewport.height}`;
        await page.goto(origin + path);
        const { covered, tested } = await page.evaluate(findCovered);
        total += tested;
        for (const text of covered) problems.add(`${where}: ${text}`);

        // The mouse goes to the middle of the link, whatever is on top there.
        for (const target of [`${base}docs/`, `${base}download/`, base]) {
          await page.goto(origin + path);
          const box = await page.locator(`.top a[href="${target}"]`).boundingBox();
          const opened = page.waitForEvent('domcontentloaded', { timeout: 3_000 }).then(
            () => page.url() === origin + target,
            () => false,
          );
          await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
          if (!(await opened)) problems.add(`${where}: a click in the header doesn't open ${target}`);
        }
      }
      await context.close();
    }
  }
} finally {
  await browser.close();
  await server.stop();
}

if (problems.size > 0) {
  console.error([...problems].join('\n'));
  process.exit(1);
}
console.log(`${total} links and controls on ${pages.length} pages can be clicked.`);
