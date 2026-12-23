import { reportBackendError } from '../ipc/backendSync';
import { cmdToggleTone } from '../ipc/commands';
import { useTransportStore } from './transportStore';

/** One second of the recorder's own 1 kHz tone, on the output that takes are played on. */
export async function testHeadphones(): Promise<void> {
  const flip = async () => {
    const now = await cmdToggleTone();
    if (now) useTransportStore.setState({ toneActive: now.toneActive });
  };
  try {
    await flip();
    await new Promise((done) => setTimeout(done, 1000));
    // A take that started in the meantime has switched it off already.
    if (useTransportStore.getState().toneActive) await flip();
  } catch (err) {
    reportBackendError(`Tone failed: ${String(err)}`, 'TONE_TEST');
  }
}
