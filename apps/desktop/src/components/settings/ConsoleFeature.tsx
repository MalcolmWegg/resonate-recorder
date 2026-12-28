import type { ReactNode } from 'react';
import { Panel } from './BridgeParts';

/** Something the recorder does with the console, in words, with its switch. */
export function ConsoleFeature({ title, on, onChange, children }: {
  title: string;
  on: boolean;
  onChange: (on: boolean) => void;
  children: ReactNode;
}) {
  return (
    <Panel title={title} on={on} onChange={onChange}>
      <div className="text-text-secondary">{children}</div>
    </Panel>
  );
}
