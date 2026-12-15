export type LineKey = 'primary' | 'backup';

export interface Line {
  ip: string;
  colo: string;
  p50: number;
  p95: number;
}

export interface Status {
  primary: Line;
  backup: Line;
  active: LineKey;
  monitor: boolean;
}

export interface Candidate extends Line {
  id: string;
}

export interface ScanProgress {
  done: number;
  total: number;
}
