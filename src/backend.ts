import type { Candidate, LineKey, ScanProgress, Status } from './types';

/**
 * 界面只认这个接口。`mock.ts` 与 `ipc.ts` 各给一份实现，
 * 后端阶段接入真实命令时，界面代码不需要改动。
 */
export interface Backend {
  readonly kind: 'mock' | 'tauri';

  getStatus(): Promise<Status>;
  getCandidates(): Promise<Candidate[]>;

  startScan(): Promise<void>;
  cancelScan(): Promise<void>;

  /** 扫描进度；返回取消订阅函数。 */
  onProgress(listener: (progress: ScanProgress) => void): () => void;
  /** 扫描过程中逐个产出通过硬淘汰的候选。 */
  onCandidate(listener: (candidate: Candidate) => void): () => void;
  /** 扫描结束，返回按 p50 升序的合格候选。 */
  onDone(listener: (result: Candidate[]) => void): () => void;

  setActiveLine(slot: LineKey): Promise<Status>;
  assignLine(slot: LineKey, ip: string): Promise<Status>;
  /** 应用线路后重置网络缓存（Windows 下执行 ipconfig /flushdns）。 */
  flushNetworkCache(): Promise<void>;
  setMonitor(on: boolean): Promise<Status>;
}
