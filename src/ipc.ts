import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Backend } from './backend';
import { createMockBackend } from './mock';
import type { Candidate, LineKey, NetworkEnv, ScanProgress, Status } from './types';

const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

function createTauriBackend(): Backend {
  return {
    kind: 'tauri',

    getStatus: () => invoke<Status>('get_status'),
    getCandidates: () => invoke<Candidate[]>('get_candidates'),
    getNetworkEnv: () => invoke<NetworkEnv>('get_network_env'),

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
    revertHosts: () => invoke<Status>('revert_hosts'),
    refreshLatency: () => invoke<Status>('refresh_latency'),
    setMonitor: (on: boolean) => invoke<Status>('set_monitor', { on }),
  };
}

let cached: Promise<Backend> | null = null;

export function resolveBackend(): Promise<Backend> {
  if (!cached) {
    cached = Promise.resolve(inTauri ? createTauriBackend() : createMockBackend());
  }
  return cached;
}
