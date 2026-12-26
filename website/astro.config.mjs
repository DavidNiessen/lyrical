import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://lyrical.niessen.dev',
  trailingSlash: 'always',
  markdown: {
    shikiConfig: { themes: { light: 'github-light', dark: 'github-dark' } },
  },
});
