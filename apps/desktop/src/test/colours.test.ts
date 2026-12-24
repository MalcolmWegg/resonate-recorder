// @vitest-environment node
import postcss from 'postcss';
import tailwindcss from 'tailwindcss';
import { describe, expect, it } from 'vitest';

const NAMES = /(?<![\w-])(?:bg|text|border|ring|fill|stroke|outline|divide|accent|from|to|via)-(?:bg|text|border|status)-[A-Za-z]+(?:\/\d+)?/g;

describe('colours', () => {
  it('makes every colour the screens ask for', async () => {
    const used = new Set<string>();
    const files = import.meta.glob<string>(['../**/*.{ts,tsx}', '!../test/**'], { query: '?raw', import: 'default', eager: true });
    for (const text of Object.values(files)) for (const m of text.match(NAMES) ?? []) used.add(m);
    expect(used.size).toBeGreaterThan(40);
    const { css } = await postcss([tailwindcss({ config: './tailwind.config.js' })]).process('@tailwind utilities;', { from: undefined });
    const missing = [...used].filter((c) => !new RegExp(`${c.replace('/', '\\\\/')}(?![\\w\\\\-])`).test(css));
    expect(missing).toEqual([]);
    expect(css).toContain('color-mix(in srgb, var(--color-text-muted) 60%, transparent)');
  });
});
