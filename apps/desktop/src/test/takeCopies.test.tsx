import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { TakeCopies } from '../components/takes/TakeCopies';

const shown = (take: { sha256?: string | null; mirrorVerified?: boolean | null }) => {
  const { container, unmount } = render(<TakeCopies take={take} />);
  const text = container.textContent;
  unmount();
  return text;
};

describe('COPIES in the take list', () => {
  it('counts only copies that were read back without a fault', () => {
    expect(shown({ sha256: 'ab', mirrorVerified: true })).toBe('2 OK');
    expect(shown({ sha256: 'ab', mirrorVerified: null })).toBe('1 OK');
    expect(shown({ sha256: null, mirrorVerified: null })).toBe('--');
  });

  it('a bad backup stays marked, whatever the next take does', () => {
    render(<TakeCopies take={{ sha256: 'ab', mirrorVerified: false }} />);
    expect(screen.getByText('NO BACKUP').title).toMatch(/missing or differs/);
  });
});
