import type { Backend } from './backend';
import type { Candidate, Line, LineKey, ScanProgress, Status } from './types';

/** 仅用于纯浏览器预览和界面自查脚本；Tauri 窗口内不使用 mock。 */
const P95_LIMIT = 999;
const SCAN_TOTAL = 48;
const SCAN_INTERVAL = 45;

function mulberry32(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const COLOS = ['HKG', 'HKG', 'HKG', 'HKG', 'SIN', 'NRT', 'ICN', 'LAX'];

function makeCandidate(rand: () => number, index: number): Candidate {
  const block = rand() < 0.5 ? [162, 159] : [104, 26];
  const ip = `${block[0]}.${block[1]}.${Math.floor(rand() * 256)}.${1 + Math.floor(rand() * 254)}`;
  const colo = COLOS[Math.floor(rand() * COLOS.length)];
  const p50 = Math.round(colo === 'HKG' ? 52 + rand() * 60 : 112 + rand() * 150);
  const p95 = rand() < 0.72 ? P95_LIMIT : Math.round(p50 * (1.6 + rand() * 1.8));
  return { id: `${ip}#${index}`, ip, colo, p50, p95 };
}

const byP50 = (a: Candidate, b: Candidate) => a.p50 - b.p50;
const isPassing = (c: Candidate) => c.p95 < P95_LIMIT;

const PRIMARY: Line = { ip: '104.26.12.1', colo: 'HKG', p50: 86, p95: 214 };
const BACKUP: Line = { ip: '162.159.4.7', colo: 'HKG', p50: 97, p95: 268 };

function pool(seed: number, count: number): Candidate[] {
  const rand = mulberry32(seed);
  const out: Candidate[] = [];
  for (let i = 0; i < count; i += 1) out.push(makeCandidate(rand, i));
  return out;
}

function initialCandidates(): Candidate[] {
  const seeded: Candidate[] = [
    { id: `${PRIMARY.ip}#seed`, ...PRIMARY },
    { id: `${BACKUP.ip}#seed`, ...BACKUP },
  ];
  const taken = new Set(seeded.map((c) => c.ip));
  const rest = pool(7, 60)
    .filter(isPassing)
    .filter((c) => !taken.has(c.ip))
    .sort(byP50)
    .slice(0, 8);
  return [...seeded, ...rest].sort(byP50);
}

export function createMockBackend(): Backend {
  let status: Status = {
    primary: PRIMARY,
    backup: { ...BACKUP },
    active: 'primary',
    monitor: false,
    pinned: false,
  };
  let candidates = initialCandidates();
  let timer: number | null = null;
  let scanSeed = 11;

  const progressListeners = new Set<(p: ScanProgress) => void>();
  const candidateListeners = new Set<(c: Candidate) => void>();
  const doneListeners = new Set<(r: Candidate[]) => void>();

  const snapshot = (): Status => ({
    primary: { ...status.primary },
    backup: status.backup ? { ...status.backup } : null,
    active: status.active,
    monitor: status.monitor,
    pinned: status.pinned,
  });

  const stop = () => {
    if (timer !== null) {
      window.clearInterval(timer);
      timer = null;
    }
  };

  return {
    kind: 'mock',

    async getStatus() {
      return snapshot();
    },

    async getCandidates() {
      return candidates.map((c) => ({ ...c }));
    },

    async getNetworkEnv() {
      return { fakeIps: [], realIps: ['104.21.45.58', '172.67.210.105'] };
    },

    async startScan() {
      if (timer !== null) return;
      const queue = pool(scanSeed, SCAN_TOTAL);
      scanSeed += 1;
      const found: Candidate[] = [];
      let done = 0;

      timer = window.setInterval(() => {
        const candidate = queue[done];
        done += 1;
        const progress: ScanProgress = { done, total: SCAN_TOTAL };
        progressListeners.forEach((listener) => listener(progress));
        if (isPassing(candidate)) {
          found.push(candidate);
          candidateListeners.forEach((listener) => listener(candidate));
        }

        if (done >= SCAN_TOTAL) {
          stop();
          candidates = [...found].sort(byP50);
          doneListeners.forEach((listener) => listener(candidates.map((c) => ({ ...c }))));
        }
      }, SCAN_INTERVAL);
    },

    async cancelScan() {
      stop();
    },

    onProgress(listener) {
      progressListeners.add(listener);
      return () => progressListeners.delete(listener);
    },

    onCandidate(listener) {
      candidateListeners.add(listener);
      return () => candidateListeners.delete(listener);
    },

    onDone(listener) {
      doneListeners.add(listener);
      return () => doneListeners.delete(listener);
    },

    async setActiveLine(slot: LineKey) {
      status = { ...status, active: slot };
      return snapshot();
    },

    async assignLine(slot: LineKey, ip: string) {
      const target = candidates.find((c) => c.ip === ip);
      if (!target) throw new Error(`候选不存在：${ip}`);
      const line: Line = { ip: target.ip, colo: target.colo, p50: target.p50, p95: target.p95 };
      status = { ...status, [slot]: line, pinned: true };
      return snapshot();
    },

    async revertHosts() {
      status = { ...status, pinned: false, active: 'primary', backup: { ...BACKUP }, primary: { ...PRIMARY } };
      return snapshot();
    },

    async refreshLatency() {
      return snapshot();
    },

    async setMonitor(on: boolean) {
      status = { ...status, monitor: on };
      return snapshot();
    },
  };
}
