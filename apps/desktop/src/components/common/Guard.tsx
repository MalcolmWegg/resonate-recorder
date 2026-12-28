import { Component, type ReactNode } from 'react';
import { noteWindowError } from '../../ipc/windowErrors';
import { FaultScreen } from './FaultScreen';

interface GuardProps {
  /** What the operator calls this part of the window. */
  name: string;
  /** A bar or a key row: it takes no more room than it needs. */
  small?: boolean;
  children: ReactNode;
}

/** Without a guard React empties the whole window when it fails to draw any part of it. */
abstract class Caught<P extends { children: ReactNode }> extends Component<P, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError(): { failed: boolean } {
    return { failed: true };
  }

  abstract part(): string;

  componentDidCatch(err: unknown): void {
    noteWindowError(`drawing ${this.part()}`, err);
  }
}

/** Around one part of the window: if it fails, the rest stays, REC and STOP above all. */
export class Guard extends Caught<GuardProps> {
  part(): string {
    return this.props.name;
  }

  render(): ReactNode {
    if (!this.state.failed) return this.props.children;
    return (
      <div
        role="alert"
        className={`flex flex-wrap items-center justify-center gap-3 px-3 py-1 bg-bg-panel border border-status-warn font-mono text-xs text-text-primary ${
          this.props.small ? '' : 'flex-1'
        }`}
      >
        <span>
          <span className="font-bold text-status-warn">{this.props.name} CANNOT BE SHOWN.</span> The recorder is not touched.
        </span>
        <button type="button" onClick={() => this.setState({ failed: false })} className="hw-key min-h-[44px] px-3">
          SHOW AGAIN
        </button>
      </div>
    );
  }
}

/** Around everything: the last resort is a new page. */
export class WindowGuard extends Caught<{ children: ReactNode }> {
  part(): string {
    return 'the window';
  }

  render(): ReactNode {
    return this.state.failed ? <FaultScreen /> : this.props.children;
  }
}
