import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { TitleBar } from '../components/top-bar/TitleBar';
import { useSlateStore } from '../stores/slateStore';

function width(px: number) {
  act(() => {
    window.innerWidth = px;
    window.dispatchEvent(new Event('resize'));
  });
}

describe('title bar on a small screen', () => {
  afterEach(() => width(1600));

  it('shortens the names and keeps every key', () => {
    render(<TitleBar />);
    const project = useSlateStore.getState().project;
    const keys = screen.getAllByRole('button').length;
    expect(screen.getByRole('banner').textContent).toContain(project);
    // 1366 wide at 125 %.
    width(1093);
    const bar = screen.getByRole('banner').textContent ?? '';
    expect(bar).not.toContain(project);
    expect(bar).not.toContain('REPORTS & DPC');
    expect(screen.getAllByRole('button')).toHaveLength(keys);
    expect(screen.getByRole('button', { name: 'REPORTS & DPC' }).textContent).toBe('REPORTS');
  });
});
