import { useCallback, useEffect, useState } from 'react';
import type { Backend } from '../backend';
import type { Candidate, ScanProgress } from '../types';

export type ScanPhase = 'idle' | 'scanning' | 'done';

const byP50 = (a: Candidate, b: Candidate) => a.p50 - b.p50;

export function useScan(backend: Backend | null) {
  const [phase, setPhase] = useState<ScanPhase>('idle');
  const [progress, setProgress] = useState<ScanProgress>({ done: 0, total: 0 });
  const [candidates, setCandidates] = useState<Candidate[]>([]);
  const [result, setResult] = useState<Candidate[] | null>(null);

  useEffect(() => {
    if (!backend) return;

    const offProgress = backend.onProgress(setProgress);
    const offCandidate = backend.onCandidate((candidate) => {
      setCandidates((prev) =>
        prev.some((c) => c.ip === candidate.ip) ? prev : [...prev, candidate].sort(byP50),
      );
    });
    const offDone = backend.onDone((final) => {
      setCandidates(final);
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
    await backend.startScan();
  }, [backend]);

  const cancel = useCallback(async () => {
    if (!backend) return;
    await backend.cancelScan();
    setPhase('idle');
  }, [backend]);

  return { phase, progress, candidates, result, setCandidates, start, cancel };
}
