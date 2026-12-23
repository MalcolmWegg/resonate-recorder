import { render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { App } from '../App';
import { useSlateStore } from '../stores/slateStore';
import { useStartupStore } from '../stores/startupStore';

describe('before the engine answers', () => {
  afterEach(() => useStartupStore.setState({ ready: true }));

  it('shows a start screen instead of values that are not real', () => {
    expect(useSlateStore.getInitialState()).toMatchObject({ scene: '1', take: 1 });
    useStartupStore.setState({ ready: false });
    const { container } = render(<App />);
    expect(screen.getByRole('status')).toHaveTextContent('Starting…');
    expect(container.textContent).not.toMatch(/12A|\d\d:\d\d:\d\d/);
  });
});
