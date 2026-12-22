import type { SidesDocumentItem, SidesElementItem, SidesSceneItem } from './intelligenceTypes';

export interface ParsedCallSheet {
  shootOrder: string[];
  cast: Array<{ character: string; actor: string }>;
  suggestions: Array<{ channel: number; trackName: string; character: string }>;
}

/** Browser/virtual fallback parser when running outside Tauri desktop IPC. */
export function parseSidesFallback(title: string, raw: string): SidesDocumentItem {
  const lines = raw.replace(/\r\n/g, '\n').split('\n');
  const scenes: SidesSceneItem[] = [];
  let current: SidesSceneItem | null = null;
  let seq = 1;

  const createScene = (num: string, heading: string, revised = false): SidesSceneItem => {
    const sc: SidesSceneItem = { sceneNumber: num, heading, revised, elements: [] };
    scenes.push(sc);
    return sc;
  };

  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = lines[i].trim();
    if (!trimmed) continue;
    const revised = trimmed.endsWith('*');
    const clean = trimmed.replace(/\*+$/, '').trim();

    const headingMatch = clean.match(/^(?:([0-9]+[A-Z]*)\s+)?((?:INT\.|EXT\.|INT\/EXT\.).*)$/i);
    if (headingMatch) {
      const num = (headingMatch[1] || String(scenes.length + 1)).toUpperCase();
      current = createScene(num, headingMatch[2].trim().toUpperCase(), revised);
      continue;
    }

    if (!current) current = createScene('1', 'INT. STAGE - DAY');
    const targetScene: SidesSceneItem = current;

    const isCharCue =
      clean.length >= 2 &&
      clean.length <= 32 &&
      clean === clean.toUpperCase() &&
      /^[A-Z0-9 .'()-]+$/.test(clean) &&
      !clean.startsWith('(');

    if (isCharCue && i + 1 < lines.length && lines[i + 1].trim()) {
      const character = clean.replace(/\s*\([^)]*\)\s*$/, '').trim();
      const dlLines: string[] = [];
      let parenthetical: string | undefined;
      while (i + 1 < lines.length && lines[i + 1].trim()) {
        i += 1;
        const nextLine = lines[i].trim().replace(/\*+$/, '').trim();
        if (!parenthetical && nextLine.startsWith('(') && nextLine.endsWith(')')) {
          parenthetical = nextLine;
        } else {
          dlLines.push(nextLine);
        }
      }
      const el: SidesElementItem = {
        id: `el-${String(seq++).padStart(4, '0')}`,
        kind: 'dialogue',
        revised,
        block: { character, parenthetical, lines: dlLines, revised, takeLinks: [] },
      };
      targetScene.elements.push(el);
      if (revised) targetScene.revised = true;
      continue;
    }

    targetScene.elements.push({
      id: `el-${String(seq++).padStart(4, '0')}`,
      kind: 'action',
      text: clean,
      revised,
    });
  }

  return {
    title,
    revisionColor: 'white',
    twoUpDetected: false,
    watermarksStripped: 0,
    rawPdfAvailable: false,
    scenes,
  };
}

/** Browser/virtual fallback parser for Call Sheet CSV (`Type,Scene/Character,Actor`). */
export function parseCallSheetFallback(csvText: string, firstLavChannel = 5): ParsedCallSheet {
  const shootOrder: string[] = [];
  const cast: Array<{ character: string; actor: string }> = [];

  // Sectioned sheets: a `Scene,...` header row, then a `Cast #,Character,Actor,...` header row.
  let mode: 'typed' | 'scenes' | 'cast' | null = null;
  let sceneCol = 0;
  let charCol = 1;
  let actorCol = 2;
  for (const rawLine of csvText.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#') || /^(shoot date|date):/i.test(line)) continue;
    const cols = line.split(',').map((c) => c.trim().replace(/^"|"$/g, ''));
    if (cols.length < 2) continue;
    const up = cols.map((c) => c.toUpperCase());
    const head = up[0];
    if (head === 'TYPE' || head === 'KIND') {
      mode = 'typed';
      continue;
    }
    if (mode !== 'typed') {
      if (up.some((c) => c.includes('CHARACTER')) && up.some((c) => c.includes('ACTOR') || c.includes('TALENT'))) {
        mode = 'cast';
        charCol = up.findIndex((c) => c.includes('CHARACTER'));
        actorCol = up.findIndex((c) => c.includes('ACTOR') || c.includes('TALENT'));
        continue;
      }
      if (up.some((c) => c === 'SCENE' || c.startsWith('SCENE'))) {
        mode = 'scenes';
        sceneCol = up.findIndex((c) => c === 'SCENE' || c.startsWith('SCENE'));
        continue;
      }
    }
    if (mode === 'scenes' || mode === 'cast') {
      const value = (mode === 'scenes' ? cols[sceneCol] : cols[charCol] ?? '').toUpperCase();
      if (mode === 'scenes' && value && !shootOrder.includes(value)) shootOrder.push(value);
      if (mode === 'cast' && value && !cast.some((c) => c.character === value)) cast.push({ character: value, actor: cols[actorCol] ?? '' });
      continue;
    }
    if (head === 'SCENE' || head === 'SHOOT') {
      const sc = cols[1].toUpperCase();
      if (sc && !shootOrder.includes(sc)) shootOrder.push(sc);
    } else if (head === 'CAST' || head === 'CHARACTER') {
      const character = cols[1].toUpperCase();
      const actor = cols[2] || '';
      if (character && !cast.some((c) => c.character === character)) {
        cast.push({ character, actor });
      }
    }
  }

  const suggestions = cast.map((entry, idx) => ({
    channel: firstLavChannel + idx,
    trackName: entry.actor ? `Lav ${entry.character} (${entry.actor})` : `Lav ${entry.character}`,
    character: entry.character,
  }));

  return { shootOrder, cast, suggestions };
}

export function formatDurationTc(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const mm = String(Math.floor(s / 60)).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  return `00:${mm}:${ss}`;
}
