import { useEffect } from 'react';
import { cmdSetWindowZoom } from '../ipc/commands';
import { useLayoutStore } from '../stores/layoutStore';

/** UI SCALE is the zoom of the window itself: every size on the screen is in pixels. */
export function useUiScale(): void {
  const uiScale = useLayoutStore((s) => s.uiScale);
  useEffect(() => {
    void cmdSetWindowZoom(uiScale).catch((err) =>
      useLayoutStore.getState().setStatusMessage(`UI SCALE not changed: ${String(err)}`),
    );
  }, [uiScale]);
}
