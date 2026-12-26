/** Prefixes a site path with the base it is deployed under. */
export const path = (to = '') => `${import.meta.env.BASE_URL.replace(/\/$/, '')}/${to}`;

export const repo = 'https://github.com/DavidNiessen/lyrical';
