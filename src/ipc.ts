import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Backend } from './backend';
import { createMockBackend } from './mock';
import type { Candidate, LineKey, ScanProgress, Status } from './types';

const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

function createTauriBackend(): Backend {
  return {
    kind: 'tauri',

    getStatus: () => invoke<Status>('get_status'),
    getCandidates: () => invoke<Candidate[]>('get_candidates'),
    startScan: () => invoke<void>('start_scan'),
    cancelScan: () => invoke<void>('cancel_scan'),

    onProgress(listener) {
      const pending = listen<ScanProgress>('scan:progress', (event) => listener(event.payload));
      return () => {
        void pending.then((off) => off());
      };
    },

    onCandidate(listener) {
      const pending = listen<Candidate>('scan:candidate', (event) => listener(event.payload));
      return () => {
        void pending.then((off) => off());
      };
    },

    onDone(listener) {
      const pending = listen<Candidate[]>('scan:done', (event) => listener(event.payload));
      return () => {
        void pending.then((off) => off());
      };
    },

    setActiveLine: (slot: LineKey) => invoke<Status>('set_active_line', { slot }),
    assignLine: (slot: LineKey, ip: string) => invoke<Status>('assign_line', { slot, ip }),
    flushNetworkCache: () => invoke<void>('flush_network_cache'),
    setMonitor: (on: boolean) => invoke<Status>('set_monitor', { on }),
  };
}

let cached: Promise<Backend> | null = null;

/**
 * 解析后端：不在 Tauri 里、或 Rust 侧仍是空实现时，自动降级到仿真数据，
 * 这样界面在纯浏览器里也能被完整验证。
 */
export function resolveBackend(): Promise<Backend> {
  if (!cached) {
    cached = (async () => {
      if (!inTauri) return createMockBackend();
      try {
        const status = await invoke<{ ready: boolean }>('backend_status');
        if (status.ready) return createTauriBackend();
      } catch {
        // 命令缺失或调用失败：按未就绪处理。
      }
      return createMockBackend();
    })();
  }
  return cached;
}
