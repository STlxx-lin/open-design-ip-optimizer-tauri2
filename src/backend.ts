import type { Candidate, LineKey, NetworkEnv, ScanProgress, Status } from './types';

/**
 * 界面只认这个接口。Tauri 窗口内永远走真实后端（ipc.ts）；
 * mock.ts 只用于纯浏览器预览与界面自查，Tauri 内绝不回退到 mock。
 */
export interface Backend {
  readonly kind: 'mock' | 'tauri';

  getStatus(): Promise<Status>;
  getCandidates(): Promise<Candidate[]>;
  getNetworkEnv(): Promise<NetworkEnv>;

  startScan(): Promise<void>;
  cancelScan(): Promise<void>;

  onProgress(listener: (progress: ScanProgress) => void): () => void;
  onCandidate(listener: (candidate: Candidate) => void): () => void;
  onDone(listener: (result: Candidate[]) => void): () => void;

  setActiveLine(slot: LineKey): Promise<Status>;
  assignLine(slot: LineKey, ip: string): Promise<Status>;
  revertHosts(): Promise<Status>;
  /** 持续监控开启时定时拉取实测延迟并刷新状态。 */
  refreshLatency(): Promise<Status>;
  setMonitor(on: boolean): Promise<Status>;
}
