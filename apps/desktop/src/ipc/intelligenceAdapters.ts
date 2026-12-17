import type { ParsedCallSheet } from './intelligenceParsers';
import type {
  SidesDialogueBlock,
  SidesDocumentItem,
  SidesElementItem,
} from './intelligenceTypes';

export interface RustSidesDocDto {
  title: string;
  revision_color: SidesDocumentItem['revisionColor'];
  two_up_detected: boolean;
  watermarks_stripped: number;
  raw_pdf_available: boolean;
  scenes: Array<{
    scene_number: string;
    heading: string;
    revised: boolean;
    elements: Array<
      | { kind: 'action'; id: string; text: string; revised: boolean }
      | {
          kind: 'dialogue';
          id: string;
          block: RustDialogueDto;
          revised: boolean;
        }
      | {
          kind: 'dual_dialogue';
          id: string;
          left: RustDialogueDto;
          right: RustDialogueDto;
          revised: boolean;
        }
    >;
  }>;
}

interface RustDialogueDto {
  character: string;
  parenthetical?: string | null;
  lines: string[];
  revised: boolean;
  take_links?: Array<{
    take_id: string;
    take_label: string;
    timecode: string;
    offset_sec: number;
  }>;
}

export interface RustCallSheetResultDto {
  data: {
    shoot_date?: string | null;
    shoot_order: string[];
    cast: Array<{ character: string; actor: string }>;
  };
  suggestions: Array<{
    channel_number: number;
    character: string;
    actor: string;
    suggested_track_name: string;
  }>;
}

function mapDialogue(d: RustDialogueDto): SidesDialogueBlock {
  return {
    character: d.character,
    parenthetical: d.parenthetical ?? undefined,
    lines: d.lines,
    revised: d.revised,
    takeLinks: (d.take_links ?? []).map((l) => ({
      takeId: l.take_id,
      takeLabel: l.take_label,
      timecode: l.timecode,
      offsetSec: l.offset_sec,
    })),
  };
}

export function adaptRustSidesDoc(dto: RustSidesDocDto): SidesDocumentItem {
  return {
    title: dto.title,
    revisionColor: dto.revision_color,
    twoUpDetected: dto.two_up_detected,
    watermarksStripped: dto.watermarks_stripped,
    rawPdfAvailable: dto.raw_pdf_available,
    scenes: dto.scenes.map((sc) => ({
      sceneNumber: sc.scene_number,
      heading: sc.heading,
      revised: sc.revised,
      elements: sc.elements.map((el): SidesElementItem => {
        if (el.kind === 'action') {
          return { id: el.id, kind: 'action', text: el.text, revised: el.revised };
        }
        if (el.kind === 'dialogue') {
          return {
            id: el.id,
            kind: 'dialogue',
            revised: el.revised,
            block: mapDialogue(el.block),
          };
        }
        return {
          id: el.id,
          kind: 'dual_dialogue',
          revised: el.revised,
          left: mapDialogue(el.left),
          right: mapDialogue(el.right),
        };
      }),
    })),
  };
}

export function adaptRustCallSheet(dto: RustCallSheetResultDto): ParsedCallSheet {
  return {
    shootOrder: dto.data.shoot_order,
    cast: dto.data.cast.map((c) => ({ character: c.character, actor: c.actor })),
    suggestions: dto.suggestions.map((s) => ({
      channel: s.channel_number,
      trackName: s.suggested_track_name,
      character: s.character,
    })),
  };
}
