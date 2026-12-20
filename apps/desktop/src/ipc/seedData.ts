import type {
  FullStateSnapshot,
  PreflightReport,
  ReportExportResult,
  ReportFormat,
  TrackInfo,
} from './types';

const PRESET_TRACKS: Array<[string, 'MIX' | 'ISO' | 'AUX', string, boolean, boolean, boolean]> = [
  ['MIX L', 'MIX', 'mix', true, true, false],
  ['MIX R', 'MIX', 'mix', true, false, false],
  ['BOOM 1', 'ISO', 'boom', true, false, false],
  ['BOOM 2', 'ISO', 'boom', true, false, false],
  ['LAV 1', 'ISO', 'lav', true, false, false],
  ['LAV 2', 'ISO', 'lav', true, false, false],
  ['LAV 3', 'ISO', 'lav', true, false, false],
  ['LAV 4', 'ISO', 'lav', true, false, false],
  ['PLANT CAR L', 'ISO', 'plant', false, true, false],
  ['PLANT CAR R', 'ISO', 'plant', false, false, false],
  ['AMB ST L', 'ISO', 'amb', false, true, false],
  ['AMB ST R', 'ISO', 'amb', false, false, false],
  ['PLAYBACK L', 'ISO', 'playback', false, true, false],
  ['PLAYBACK R', 'ISO', 'playback', false, false, false],
  ['AUX SPARE', 'ISO', 'aux', false, false, false],
  ['LTC IN (EXCL)', 'AUX', 'ltc', false, false, true],
];

export function createInitialSnapshot(): FullStateSnapshot {
  const tracks: TrackInfo[] = PRESET_TRACKS.map(([name, role, colorGroup, armed, linked, ltc], i) => ({
    index: i,
    number: i + 1,
    name,
    role,
    colorGroup,
    armed,
    solo: false,
    pfl: false,
    mute: ltc,
    stereoLinkedNext: linked,
    gainDb: 0,
    pan: linked ? -1 : i > 0 && PRESET_TRACKS[i - 1][4] ? 1 : 0,
    duganMode: role === 'ISO' && colorGroup === 'lav' ? 'AUTO' : 'OFF',
    duganWeightDb: 0,
    duganGrDb: 0,
    inputSource: i,
    ltcChannel: ltc,
  }));

  const isDesktop = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  return {
    project: 'UNTITLED_SHOW',
    roll: 'S001',
    scene: isDesktop ? '1' : '12A',
    take: isDesktop ? 1 : 4,
    notes: '',
    fps: '23.976',
    sampleRate: 48000,
    bitDepth: 24,
    preRollSecs: 5,
    transport: 'idle',
    timecode: isDesktop ? '00:00:00:00' : '01:23:45:00',
    tcSource: isDesktop ? 'INT FREE-RUN' : 'LTC CH16',
    tcLocked: !isDesktop,
    toneActive: false,
    holdToneOnRec: false,
    wildArmed: false,
    prepMode: false,
    drives: isDesktop ? [] : [
      {
        id: 'primary',
        role: 'PRIMARY',
        label: 'PROD_NVME_A',
        path: 'D:\\Resonate_Rolls',
        volumeGuid: '\\\\?\\Volume{a100-4800-9000-0001}\\',
        freeGb: 1420,
        remainingHhmm: '68:20',
        status: 'OK',
        queuePct: 2,
        verifiedCount: 3,
      },
      {
        id: 'backup',
        role: 'BACKUP',
        label: 'DIT_SD_B',
        path: 'E:\\Resonate_Mirror',
        volumeGuid: '\\\\?\\Volume{b200-4800-9000-0002}\\',
        freeGb: 242.5,
        remainingHhmm: '11:40',
        status: 'OK',
        queuePct: 3,
        verifiedCount: 3,
      },
    ],
    tracks,
    takes: isDesktop ? [] : [
      {
        id: 'tk-0003',
        scene: '12A',
        take: 3,
        roll: 'S001',
        tcStart: '01:21:14:08',
        durationSecs: 142.5,
        durationTc: '00:02:22',
        trackCount: 8,
        circled: true,
        wildTrack: false,
        falseTake: false,
        notes: 'Clean boom; slight AC hum at tail',
        filename: '12A_T03.WAV',
        verified: true,
        trackNames: ['MIX L', 'MIX R', 'BOOM 1', 'BOOM 2', 'LAV 1 — MAYA', 'LAV 2 — COLE'],
      },
      {
        id: 'tk-0002',
        scene: '12A',
        take: 2,
        roll: 'S001',
        tcStart: '01:18:40:12',
        durationSecs: 28,
        durationTc: '00:00:28',
        trackCount: 8,
        circled: false,
        wildTrack: false,
        falseTake: true,
        notes: 'Plane overhead — False start',
        filename: '12A_T02.WAV',
        verified: true,
        trackNames: ['MIX L', 'MIX R', 'BOOM 1', 'BOOM 2', 'LAV 1 — MAYA', 'LAV 2 — COLE'],
      },
      {
        id: 'tk-0001',
        scene: '12A',
        take: 1,
        roll: 'S001',
        tcStart: '01:14:02:00',
        durationSecs: 64,
        durationTc: '00:01:04',
        trackCount: 8,
        circled: false,
        wildTrack: true,
        falseTake: false,
        notes: 'Room tone — Stage A quiet',
        filename: '12A_WILD_T01.WAV',
        verified: true,
        trackNames: ['MIX L', 'MIX R', 'BOOM 1', 'BOOM 2'],
      },
    ],
    monitor: {
      outputMode: 'DEDICATED_OUT',
      source: 'MIX_LR',
      soloMode: 'EXCLUSIVE',
      dim: false,
      slateActive: false,
      privateLineActive: false,
      printSlateToIsos: false,
      mixLimiterEnabled: true,
      meterTap: 'PRE_FADER',
      levelPct: 78,
    },
    banners: [],
    dpcPeakUs: 142,
    dpcP99Us: 198,
    dpcSeverity: 'GREEN',
  };
}

export function generateLocalReportPreview(
  project: string,
  roll: string,
  takes: FullStateSnapshot['takes'],
  format: ReportFormat,
): ReportExportResult {
  const header = 'Scene,Take,Roll,TC_Start,Duration,Tracks,Circled,Wild,False,Notes,Filename';
  const rows = takes.map(
    (t) =>
      `"${t.scene}",${String(t.take).padStart(2, '0')},"${t.roll}","${t.tcStart}","${t.durationTc}",${t.trackCount},${t.circled},${t.wildTrack},${t.falseTake},"${t.notes.replace(/"/g, '""')}","${t.filename}"`,
  );
  const preview =
    format === 'CSV'
      ? [header, ...rows].join('\n')
      : format === 'ALE'
        ? `Heading\nFIELD_DELIM\tTABS\nVIDEO_FORMAT\t1080\nFPS\t23.976\n\nColumn\nName\tScene\tTake\tTape\tStart\tDuration\tComments\n\nData\n${takes.map((t) => `${t.filename}\t${t.scene}\t${String(t.take).padStart(2, '0')}\t${t.roll}\t${t.tcStart}\t${t.durationTc}\t${t.notes}`).join('\n')}`
        : format === 'RPP'
          ? `<REAPER_PROJECT 0.1 "7.0"\n  SAMPLERATE 48000 1 0\n  // ${takes.length} takes from ${project} ${roll}\n>`
          : `PDF 1.4 Landscape Sound Report — ${project} / ${roll} (${takes.length} takes, False Takes struck through)`;
  return {
    format,
    filename: `${project}_${roll}_SoundReport.${format.toLowerCase()}`,
    byteLen: preview.length,
    preview,
  };
}

export function generateLocalPreflight(): PreflightReport {
  return {
    overall: 'Pass',
    items: [
      { id: 'power', label: 'Power Plan', status: 'Pass', detail: 'High Performance active (Core-0 isolated)' },
      { id: 'usb', label: 'USB Selective Suspend', status: 'Pass', detail: 'Disabled across audio hubs' },
      { id: 'pcie', label: 'PCIe ASPM', status: 'Pass', detail: 'Link power management OFF' },
      { id: 'dpc', label: 'DPC / ISR Jitter P99', status: 'Pass', detail: '198 µs (< 500 µs Green target)' },
      { id: 'drives', label: 'Primary & Backup Throughput', status: 'Pass', detail: 'NVMe A + SD B > 12x 64ch bitrate' },
      { id: 'fs', label: 'Filesystem Limits', status: 'Pass', detail: 'NTFS / exFAT 128KB (RF64 safe)' },
    ],
  };
}
