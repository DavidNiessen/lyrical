import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://davidniessen.github.io',
  base: '/lyrical',
  trailingSlash: 'always',
  markdown: {
    shikiConfig: { themes: { light: 'github-light', dark: 'github-dark' } },
  },
});
