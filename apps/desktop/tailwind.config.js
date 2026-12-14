/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      fontFamily: {
        mono: ['"IBM Plex Mono"', '"JetBrains Mono"', '"Fira Code"', 'ui-monospace', 'monospace'],
        sans: ['"Inter"', '"Roboto"', 'system-ui', 'sans-serif'],
      },
      colors: {
        bg: {
          base: 'var(--color-bg-base)',
          panel: 'var(--color-bg-panel)',
          inset: 'var(--color-bg-inset)',
          raised: 'var(--color-bg-raised)',
        },
        border: {
          hard: 'var(--color-border-hard)',
          soft: 'var(--color-border-soft)',
          active: 'var(--color-border-active)',
        },
        text: {
          primary: 'var(--color-text-primary)',
          secondary: 'var(--color-text-secondary)',
          muted: 'var(--color-text-muted)',
          inverse: 'var(--color-text-inverse)',
        },
        status: {
          rec: 'var(--color-rec)',
          recDim: 'var(--color-rec-dim)',
          warn: 'var(--color-warn)',
          ok: 'var(--color-ok)',
          rms: 'var(--color-rms)',
          accent: 'var(--color-accent)',
          accentHover: 'var(--color-accent-hover)',
          info: 'var(--color-info)',
          falseTake: 'var(--color-false-take)',
          wild: 'var(--color-wild-track)',
          circle: 'var(--color-circle)',
          tone: 'var(--color-tone)',
        },
      },
    },
  },
  plugins: [],
};
