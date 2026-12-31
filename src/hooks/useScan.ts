import { useCallback, useEffect, useState } from 'react';
import type { Backend } from '../backend';
import type { Candidate, ScanProgress } from '../types';

export type ScanPhase = 'idle' | 'scanning' | 'done';

const sortByP50 = (list: Candidate[]) =>
  [...list].sort((a, b) => a.p50 - b.p50 || a.p95 - b.p95);

export function useScan(backend: Backend | null) {
  const [phase, setPhase] = useState<ScanPhase>('idle');
  const [progress, setProgress] = useState<ScanProgress>({ done: 0, total: 0 });
  const [candidates, setCandidates] = useState<Candidate[]>([]);
  const [result, setResult] = useState<Candidate[] | null>(null);

  useEffect(() => {
    if (!backend) return;

    const offProgress = backend.onProgress(setProgress);
    const offCandidate = backend.onCandidate((candidate) => {
      setCandidates((prev) => {
        const rest = prev.filter((c) => c.ip !== candidate.ip);
        return sortByP50([...rest, candidate]);
      });
    });
    const offDone = backend.onDone((final) => {
      setCandidates((prev) => (final.length > 0 ? final : prev));
      setResult(final);
      setPhase('done');
    });

    return () => {
      offProgress();
      offCandidate();
      offDone();
    };
  }, [backend]);

  const start = useCallback(async () => {
    if (!backend) return;
    setResult(null);
    setCandidates([]);
    setProgress({ done: 0, total: 0 });
    setPhase('scanning');
    try {
      await backend.startScan();
    } catch (err) {
      setPhase('done');
      throw err;
    }
  }, [backend]);

  const cancel = useCallback(async () => {
    if (!backend) return;
    await backend.cancelScan();
    setPhase('idle');
  }, [backend]);

  return { phase, progress, candidates, result, setCandidates, start, cancel };
}
