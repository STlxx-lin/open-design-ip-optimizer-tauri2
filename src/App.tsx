import { useEffect, useRef, useState } from 'react';
import type { Backend } from './backend';
import { ApplyButton } from './components/ApplyButton';
import { FocalStatus } from './components/FocalStatus';
import { OptimizeButton } from './components/OptimizeButton';
import { ResultList } from './components/ResultList';
import { TopBar } from './components/TopBar';
import { useScan } from './hooks/useScan';
import { resolveBackend } from './ipc';
import type { LineKey, Status } from './types';

const NOTICE_MS = 2600;

export default function App() {
  const [backend, setBackend] = useState<Backend | null>(null);
  const [status, setStatus] = useState<Status | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const noticeTimer = useRef<number | null>(null);
  const { phase, progress, candidates, result, setCandidates, start, cancel } = useScan(backend);

  useEffect(() => {
    let alive = true;
    resolveBackend().then(async (resolved) => {
      const [next, list] = await Promise.all([resolved.getStatus(), resolved.getCandidates()]);
      if (!alive) return;
      setBackend(resolved);
      setStatus(next);
      setSelected(next[next.active].ip);
      setCandidates(list);
    });
    return () => {
      alive = false;
    };
  }, [setCandidates]);

  // 优选只负责扫描并选中第一名；写入线路必须按「应用」。
  useEffect(() => {
    if (phase !== 'done' || !result || result.length === 0) return;
    setSelected(result[0].ip);
  }, [phase, result]);

  useEffect(
    () => () => {
      if (noticeTimer.current !== null) window.clearTimeout(noticeTimer.current);
    },
    [],
  );

  if (!status) return <div className="app" />;

  const activeLine = status[status.active];
  const canApply = selected !== null && selected !== activeLine.ip;

  const showNotice = (text: string) => {
    setNotice(text);
    if (noticeTimer.current !== null) window.clearTimeout(noticeTimer.current);
    noticeTimer.current = window.setTimeout(() => setNotice(null), NOTICE_MS);
  };

  const handleActive = async (slot: LineKey) => {
    if (!backend) return;
    const next = await backend.setActiveLine(slot);
    setStatus(next);
    setSelected(next[slot].ip);
  };

  const handleSelect = (ip: string) => setSelected(ip);

  const handleApply = async () => {
    if (!backend || !selected || !canApply) return;
    setStatus(await backend.assignLine(status.active, selected));
    try {
      await backend.flushNetworkCache();
      showNotice('已应用，已重置网络缓存');
    } catch {
      showNotice('已应用，但重置网络缓存失败');
    }
  };

  const handleMonitor = async (on: boolean) => {
    if (!backend) return;
    setStatus(await backend.setMonitor(on));
  };

  return (
    <div className="app">
      <TopBar monitor={status.monitor} onMonitorChange={handleMonitor} />

      <main className="main">
        <div className="col-left">
          <FocalStatus line={activeLine} active={status.active} onActiveChange={handleActive} />
          <div className="actions">
            <OptimizeButton phase={phase} progress={progress} onStart={start} onCancel={cancel} />
            <ApplyButton disabled={!canApply} onClick={handleApply} />
          </div>
          <p
            className={`notice${notice ? ' notice--on' : ''}`}
            role="status"
            aria-live="polite"
          >
            {notice ?? ''}
          </p>
        </div>

        <ResultList candidates={candidates} selectedIp={selected} onSelect={handleSelect} />
      </main>
    </div>
  );
}
