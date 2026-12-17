import type {
  PinnedCueItem,
  QcMarkerItem,
  RfOverlayInfo,
  SidesDocumentItem,
  TakeTranscriptItem,
} from './intelligenceTypes';

export const SEED_SIDES_DOC: SidesDocumentItem = {
  title: 'Day12_Blue_Sides.pdf',
  revisionColor: 'blue',
  twoUpDetected: true,
  watermarksStripped: 6,
  rawPdfAvailable: true,
  scenes: [
    {
      sceneNumber: '12A',
      heading: 'INT. WAREHOUSE - NIGHT',
      revised: true,
      elements: [
        {
          id: 'el-0001',
          kind: 'action',
          text: 'Sodium lights hum overhead. Rain drums against the roll-up steel door.',
          revised: false,
        },
        {
          id: 'el-0002',
          kind: 'dialogue',
          revised: true,
          block: {
            character: 'ALEX',
            parenthetical: '(low, into comms)',
            lines: ['Keep the generator quiet until we clear the loading dock.'],
            revised: true,
            takeLinks: [
              { takeId: 'tk-0001', takeLabel: 'T01', timecode: '01:02:11:04', offsetSec: 3.5 },
              { takeId: 'tk-0002', takeLabel: 'T02', timecode: '01:08:42:12', offsetSec: 2.1 },
            ],
          },
        },
        {
          id: 'el-0003',
          kind: 'dialogue',
          revised: false,
          block: {
            character: 'SARAH',
            lines: ['Copy that, moving to the north catwalk now.'],
            revised: false,
            takeLinks: [
              { takeId: 'tk-0002', takeLabel: 'T02', timecode: '01:08:49:00', offsetSec: 8.6 },
            ],
          },
        },
        {
          id: 'el-0004',
          kind: 'dual_dialogue',
          revised: true,
          left: {
            character: 'ALEX',
            lines: ['Cut the main breaker now!'],
            revised: true,
            takeLinks: [],
          },
          right: {
            character: 'SARAH',
            lines: ['Wait — the vault door is still armed!'],
            revised: false,
            takeLinks: [],
          },
        },
      ],
    },
    {
      sceneNumber: '12B',
      heading: 'EXT. LOADING DOCK - NIGHT',
      revised: false,
      elements: [
        {
          id: 'el-0005',
          kind: 'dialogue',
          revised: false,
          block: {
            character: 'MARCUS',
            lines: ['Rolling into position on the alley side. Clear for sound.'],
            revised: false,
            takeLinks: [],
          },
        },
      ],
    },
  ],
};

export const SEED_PINNED_CUES: PinnedCueItem[] = [
  {
    id: 'cue-001',
    sceneNumber: '12A',
    elementId: 'el-0004',
    text: 'Cue Boom 2 — steel door slam headroom',
    color: '#FFB000',
    author: 'Mixer',
  },
];

export const SEED_RF_OVERLAY: Record<number, RfOverlayInfo> = {
  4: {
    brand: 'shure_axient',
    receiverId: 'AD4Q-1',
    rxChannel: 1,
    mappedTrack: 4,
    txName: 'ALEX',
    frequencyMhz: 542.375,
    rfLevelDbm: -64,
    rfPercent: 84,
    batteryPercent: 78,
    batteryMinutesRemaining: 310,
    rfDropout: false,
    lowBatteryAlert: false,
  },
  5: {
    brand: 'sound_devices_a20',
    receiverId: 'NEXUS-A',
    rxChannel: 2,
    mappedTrack: 5,
    txName: 'SARAH',
    frequencyMhz: 548.125,
    rfLevelDbm: -69,
    rfPercent: 74,
    batteryPercent: 12,
    batteryMinutesRemaining: 28,
    rfDropout: false,
    lowBatteryAlert: true,
  },
  6: {
    brand: 'wisycom',
    receiverId: 'MCR54-1',
    rxChannel: 3,
    mappedTrack: 6,
    txName: 'MARCUS',
    frequencyMhz: 554.85,
    rfLevelDbm: -73,
    rfPercent: 66,
    batteryPercent: 61,
    batteryMinutesRemaining: 225,
    rfDropout: false,
    lowBatteryAlert: false,
  },
};

export const SEED_QC_MARKERS: QcMarkerItem[] = [
  {
    id: 'qc-0001',
    timecode: '01:08:45:10',
    offsetSec: 5.4,
    channelIndex: 5,
    channelName: 'Lav 2 (Sarah)',
    kind: 'phase_cancellation',
    badge: 'Ø PHASE',
    severity: 'warn',
    detail: 'Ø PHASE Boom 1 vs Lav 2 (r=-0.64 @ +1.1ms)',
  },
  {
    id: 'qc-0002',
    timecode: '01:09:02:00',
    offsetSec: 22.0,
    channelIndex: 2,
    channelName: 'Boom 1',
    kind: 'hum_60hz',
    badge: '60Hz HUM',
    severity: 'warn',
    detail: '60 Hz HVAC/mains hum (-34.2 dBFS)',
  },
];

export const SEED_TRANSCRIPTS: TakeTranscriptItem[] = [
  {
    takeId: 'tk-0001',
    roll: 'S001',
    scene: '12A',
    take: 1,
    modelId: 'base.en',
    language: 'en',
    segments: [
      {
        startSec: 3.5,
        endSec: 7.2,
        timecode: '01:02:11:04',
        text: 'Keep the generator quiet until we clear the loading dock.',
        confidence: 0.96,
      },
    ],
  },
  {
    takeId: 'tk-0002',
    roll: 'S001',
    scene: '12A',
    take: 2,
    modelId: 'base.en',
    language: 'en',
    segments: [
      {
        startSec: 2.1,
        endSec: 5.8,
        timecode: '01:08:42:12',
        text: 'Keep the generator quiet until we clear the loading dock.',
        confidence: 0.97,
      },
      {
        startSec: 8.6,
        endSec: 12.1,
        timecode: '01:08:49:00',
        text: 'Copy that, moving to the north catwalk now. Check the vault door.',
        confidence: 0.94,
      },
    ],
  },
];
