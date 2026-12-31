export type LineKey = 'primary' | 'backup';

export interface Line {
  ip: string;
  colo: string;
  p50: number;
  p95: number;
}

export interface Status {
  primary: Line;
  backup: Line | null;
  active: LineKey;
  monitor: boolean;
  /** hosts 中是否已写入优选托管段 */
  pinned: boolean;
  /** 最近一次后端写操作的真实结果消息 */
  message?: string;
}

export interface Candidate extends Line {
  id: string;
}

export interface ScanProgress {
  done: number;
  total: number;
}

export interface NetworkEnv {
  fakeIps: string[];
  realIps: string[];
}
