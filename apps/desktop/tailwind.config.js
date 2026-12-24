/**
 * A colour from tokens.css. Tailwind cannot take a `var()` apart, so without this it leaves out
 * every see-through class (`bg-text-muted/60`) and what it should colour cannot be seen.
 */
const color =
  (name) =>
  ({ opacityValue } = {}) =>
    opacityValue === undefined || String(opacityValue).startsWith('var(')
      ? `var(${name})`
      : `color-mix(in srgb, var(${name}) ${Number(opacityValue) * 100}%, transparent)`;

/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      opacity: { 12: '0.12' },
      fontFamily: {
        mono: ['"IBM Plex Mono"', '"JetBrains Mono"', '"Fira Code"', 'ui-monospace', 'monospace'],
        sans: ['"Inter"', '"Roboto"', 'system-ui', 'sans-serif'],
      },
      colors: {
        bg: {
          base: color('--color-bg-base'),
          panel: color('--color-bg-panel'),
          inset: color('--color-bg-inset'),
          raised: color('--color-bg-raised'),
        },
        border: {
          hard: color('--color-border-hard'),
          soft: color('--color-border-soft'),
          active: color('--color-border-active'),
        },
        text: {
          primary: color('--color-text-primary'),
          secondary: color('--color-text-secondary'),
          muted: color('--color-text-muted'),
          inverse: color('--color-text-inverse'),
        },
        status: {
          rec: color('--color-rec'),
          recDim: color('--color-rec-dim'),
          warn: color('--color-warn'),
          ok: color('--color-ok'),
          rms: color('--color-rms'),
          accent: color('--color-accent'),
          accentHover: color('--color-accent-hover'),
          info: color('--color-info'),
          falseTake: color('--color-false-take'),
          wild: color('--color-wild-track'),
          circle: color('--color-circle'),
          tone: color('--color-tone'),
        },
      },
    },
  },
  plugins: [],
};
