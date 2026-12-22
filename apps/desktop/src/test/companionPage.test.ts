import { describe, expect, it, vi } from 'vitest';
import HTML from '../../../../crates/rr-control/src/companion/index.html?raw';

type Companion = { applySides: (s: unknown) => void; applyStatus: (s: unknown) => void; safeColor: (c: unknown) => string | null };

/** Load the real companion page into the test DOM and run its script with network stubs. */
function loadPage() {
  const parsed = new DOMParser().parseFromString(HTML, 'text/html');
  const script = parsed.querySelector('script')?.textContent ?? '';
  parsed.querySelectorAll('script').forEach((n) => n.remove());
  document.body.className = '';
  document.body.replaceChildren(...[...parsed.body.childNodes].map((n) => document.importNode(n, true)));
  vi.stubGlobal('fetch', () => Promise.resolve({ ok: false, status: 403, json: () => Promise.resolve(null) }));
  vi.stubGlobal('WebSocket', class { onopen = null; onclose = null; onmessage = null; close() { /* no-op */ } });
  Element.prototype.scrollIntoView = () => undefined;
  new Function(script)();
  return { api: (window as unknown as { rrCompanion: Companion }).rrCompanion, doc: document };
}

const ATTACK = '<img src=x onerror="window.pwned=1">';

describe('LAN companion page', () => {
  it('renders a script line containing <img onerror=…> as text, never as markup', () => {
    const { api, doc } = loadPage();
    api.applySides({
      scene_number: '12<b>',
      heading: '<script>window.pwned=1</script>',
      active_element_id: 'el-1',
      next_speaker_label: '<i>NEXT</i>',
      lines: [
        { id: 'el-1', kind: 'dialogue', character: `MARA${ATTACK}`, channel_pill: '<u>CH 02</u>', color_hex: 'red;background:url(javascript:alert(1))', parenthetical: ATTACK, text: `Tie it off. ${ATTACK}`, revised: false },
        { id: 'el-2', kind: 'dual_dialogue', character: 'A', color_hex: '#2E7D32', text: ATTACK, secondary_character: ATTACK, secondary_color_hex: 'expression(1)', secondary_text: ATTACK, revised: false },
        { id: 'el-3', kind: 'action', text: ATTACK, revised: false },
      ],
      cues: [{ id: 'c', element_id: 'el-1', text: ATTACK, author: '<b>x</b>', color: 'url(x)' }],
    });
    const host = doc.getElementById('script');
    expect(host?.querySelector('img, script, b, i, u')).toBeNull();
    expect(host?.textContent).toContain(ATTACK);
    expect(doc.getElementById('sidesLines')?.textContent).toContain(`Tie it off. ${ATTACK}`);
    expect((doc.defaultView as unknown as { pwned?: number }).pwned).toBeUndefined();
    const styled = [...doc.querySelectorAll<HTMLElement>('#sidesLines [style]')].map((e) => e.getAttribute('style') ?? '');
    expect(styled.join(' ')).not.toMatch(/url|expression|javascript|red/);
  });

  it('accepts only hex colours', () => {
    const { api } = loadPage();
    expect(api.safeColor('#2E7D32')).toBe('#2E7D32');
    expect(api.safeColor('#abc')).toBe('#abc');
    for (const bad of ['red', '#12345', '#2E7D32;x:y', 'url(x)', '', null, 7]) expect(api.safeColor(bad)).toBeNull();
  });

  it('highlights the active line and the next speaker, and shows status in the header', () => {
    const { api, doc } = loadPage();
    api.applyStatus({ timecode: '01:02:03:04', recording: true, scene: '12', take: 3, roll: 'S001' });
    api.applySides({
      scene_number: '12', heading: 'INT. FERRY', active_element_id: 'a',
      lines: [
        { id: 'a', kind: 'dialogue', character: 'MARA', text: 'One.', revised: false },
        { id: 'b', kind: 'action', text: 'Beat.', revised: false },
        { id: 'c', kind: 'dialogue', character: 'JONAH', text: 'Two.', revised: false },
      ],
      cues: [],
    });
    expect(doc.querySelector('.el.active')?.getAttribute('data-id')).toBe('a');
    expect(doc.querySelector('.el.next')?.getAttribute('data-id')).toBe('c');
    expect(doc.getElementById('tc')?.textContent).toBe('01:02:03:04');
    expect(doc.getElementById('recBadge')?.textContent).toContain('REC');
    expect(doc.getElementById('take')?.textContent).toBe('T03');
  });
});
