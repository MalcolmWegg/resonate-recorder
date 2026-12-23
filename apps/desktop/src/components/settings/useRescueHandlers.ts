import { buildDemoRescueTake } from "./AlwaysRecordRescueBar";
import {
  cmdRescueMissedTake,
  cmdRescueMissedTakeByTc,
  type AlwaysRecordConfig,
} from "../../ipc/commands";
import { refreshFromBackend } from "../../ipc/backendSync";
import { isTauriRuntime } from "../../ipc/daemonClient";
import { useLayoutStore } from "../../stores/layoutStore";
import { useSlateStore } from "../../stores/slateStore";
import { useTakesStore } from "../../stores/takesStore";

/**
 * Missed-take rescue handlers. In the desktop app a failed rescue is reported as a failure
 * and nothing is added to the take log; simulated takes exist only in the browser preview.
 */
export function useRescueHandlers(
  cfg: AlwaysRecordConfig,
  setFeedback: (msg: string | null) => void,
) {
  const prependTake = useTakesStore((s) => s.prependTake);
  const setStatusMessage = useLayoutStore((s) => s.setStatusMessage);
  // The recorder has logged the take and moved on to the next number: show both.
  const showRescued = async (id: string) => {
    await refreshFromBackend().catch(() => undefined);
    useTakesStore.getState().selectTake(id);
  };
  const slate = useSlateStore();

  const handleRescue = async (secs: number) => {
    if (isTauriRuntime()) {
      // Never pretend: a failed rescue must say so, and nothing is added to the take log.
      try {
        const native = await cmdRescueMissedTake(secs);
        if (native) {
          await showRescued(native.id);
          setFeedback(
            `${native.filename} in Roll ${native.roll}: ${native.notes}`,
          );
          setStatusMessage(`Rescued missed take: ${native.filename}`);
        } else {
          setFeedback(
            "RESCUE FAILED — no audio was recovered. Nothing was added to the take log.",
          );
        }
      } catch (err) {
        setFeedback(
          `RESCUE FAILED — ${String(err)}. Nothing was added to the take log.`,
        );
        setStatusMessage("Rescue failed — missed take NOT recovered");
      }
      return;
    }
    const demo = buildDemoRescueTake({
      scene: slate.scene,
      take: slate.take,
      roll: slate.roll,
      tcStart: "01:00:00:00",
      durationSecs: secs,
      trackCount:
        cfg.trackMode === "mix_only" ? 2 : cfg.customTrackIndices.length || 2,
      notes: `RESCUED MISSED TAKE (${secs}s Always-Record)`,
      suffix: "RESCUE",
    });
    prependTake(demo);
    setFeedback(
      `DEMO (browser preview): simulated rescue of ${demo.filename} (${secs}s) — no audio`,
    );
    setStatusMessage(`Rescued missed take: ${demo.filename}`);
  };

  const handleRescueTcRange = async (tcIn: string, tcOut: string) => {
    const tcRe = /^\d{2}:\d{2}:\d{2}[:;]\d{2}$/;
    if (!tcRe.test(tcIn) || !tcRe.test(tcOut)) {
      setFeedback("Enter valid TC IN and TC OUT (HH:MM:SS:FF)");
      return;
    }
    if (isTauriRuntime()) {
      try {
        const native = await cmdRescueMissedTakeByTc(tcIn, tcOut);
        if (native) {
          await showRescued(native.id);
          setFeedback(`Rescued ${native.filename} (${tcIn} → ${tcOut})`);
          setStatusMessage(`Rescued TC take: ${native.filename}`);
        } else {
          setFeedback(
            "RESCUE FAILED — no audio was recovered. Nothing was added to the take log.",
          );
        }
      } catch (err) {
        setFeedback(
          `RESCUE FAILED — ${String(err)}. Nothing was added to the take log.`,
        );
        setStatusMessage("Rescue failed — missed take NOT recovered");
      }
      return;
    }
    const demo = buildDemoRescueTake({
      scene: slate.scene,
      take: slate.take,
      roll: slate.roll,
      tcStart: tcIn,
      durationSecs: 90,
      trackCount:
        cfg.trackMode === "mix_only" ? 2 : cfg.customTrackIndices.length || 2,
      notes: `RESCUED TC ${tcIn} → ${tcOut}`,
      suffix: "RESCUE_TC",
    });
    prependTake(demo);
    setFeedback(
      `DEMO (browser preview): simulated rescue of ${demo.filename} (${tcIn} → ${tcOut}) — no audio`,
    );
    setStatusMessage(`Rescued TC take: ${demo.filename}`);
  };

  return { handleRescue, handleRescueTcRange };
}
