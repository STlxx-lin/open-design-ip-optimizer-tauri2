import { useCallback, useEffect, useRef, useState } from 'react';
import type { Backend } from './backend';
import { ApplyButton } from './components/ApplyButton';
import { FocalStatus } from './components/FocalStatus';
import { OptimizeButton } from './components/OptimizeButton';
import { ResultList } from './components/ResultList';
import { TopBar } from './components/TopBar';
import { useScan } from './hooks/useScan';
import { resolveBackend } from './ipc';
import type { LineKey, Status } from './types';

const NOTICE_MS = 4200;

function activeLineIp(status: Status): string {
  if (status.active === 'backup' && status.backup) return status.backup.ip;
  return status.primary.ip;
}

export default function App() {
  const [backend, setBackend] = useState<Backend | null>(null);
  const [status, setStatus] = useState<Status | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [proxyWarn, setProxyWarn] = useState(false);
  const noticeTimer = useRef<number | null>(null);
  const { phase, progress, candidates, start, cancel } = useScan(backend);

  useEffect(() => {
    let alive = true;
    resolveBackend().then(async (resolved) => {
      try {
        const next = await resolved.getStatus();
        if (!alive) return;
        setBackend(resolved);
        setStatus(next);
        setSelected(activeLineIp(next));
        resolved.getNetworkEnv().then((env) => {
          if (alive) setProxyWarn(env.fakeIps.length > 0);
        });
      } catch (err) {
        if (alive) showNotice(`读取状态失败：${String(err)}`);
      }
    });
    return () => {
      alive = false;
    };
  }, []);

  // 优选扫描结束：选中第一个结果（不自动写 hosts）
  useEffect(() => {
    if (phase !== 'done') return;
    setSelected((prev) => prev ?? candidates[0]?.ip ?? null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [phase]);

  // 持续监控：开启时定时实测当前线路延迟并刷新显示
  useEffect(() => {
    if (!backend || !status?.monitor) return;
    const timer = window.setInterval(() => {
      backend.refreshLatency().then(setStatus).catch(() => {});
    }, 5000);
    return () => window.clearInterval(timer);
  }, [backend, status?.monitor]);

  useEffect(
    () => () => {
      if (noticeTimer.current !== null) window.clearTimeout(noticeTimer.current);
    },
    [],
  );

  const showNotice = useCallback((text: string) => {
    setNotice(text);
    if (noticeTimer.current !== null) window.clearTimeout(noticeTimer.current);
    noticeTimer.current = window.setTimeout(() => setNotice(null), NOTICE_MS);
  }, []);

  if (!status) return <div className="app" />;

  const activeLine =
    status.active === 'backup' && status.backup ? status.backup : status.primary;
  const canApply =
    !busy && phase !== 'scanning' && selected !== null && selected !== '';

  const handleActive = async (slot: LineKey) => {
    if (!backend || busy) return;
    setBusy(true);
    try {
      const next = await backend.setActiveLine(slot);
      setStatus(next);
      const line = next[slot === 'backup' && next.backup ? 'backup' : 'primary'];
      if (line) setSelected(line.ip);
    } catch (err) {
      showNotice(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSelect = (ip: string) => setSelected(ip);

  const handleApply = async () => {
    if (!backend || !selected || !canApply) return;
    setBusy(true);
    showNotice('正在校验线路并请求写入授权…');
    try {
      const next = await backend.assignLine(status.active, selected);
      setStatus(next);
      setSelected(activeLineIp(next));
      showNotice(next.message || '已写入 hosts 并重置网络缓存');
    } catch (err) {
      showNotice(`应用失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleRevert = async () => {
    if (!backend || busy) return;
    setBusy(true);
    showNotice('正在回滚 hosts…');
    try {
      const next = await backend.revertHosts();
      setStatus(next);
      setSelected(next.primary.ip);
      showNotice(next.message || '已删除 hosts 优选段并重置网络缓存');
    } catch (err) {
      showNotice(`回滚失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleStart = () => {
    start().catch((err) => showNotice(`扫描失败：${String(err)}`));
  };

  const handleMonitor = async (on: boolean) => {
    if (!backend) return;
    try {
      setStatus(await backend.setMonitor(on));
    } catch (err) {
      showNotice(String(err));
    }
  };

  return (
    <div className="app">
      <TopBar monitor={status.monitor} onMonitorChange={handleMonitor} proxyWarn={proxyWarn} />

      <main className="main">
        <div className="col-left">
          <FocalStatus line={activeLine} active={status.active} onActiveChange={handleActive} />
          <div className="actions">
            <OptimizeButton phase={phase} progress={progress} onStart={handleStart} onCancel={cancel} />
            <ApplyButton disabled={!canApply} onClick={handleApply} />
          </div>
          <div className="sub-actions">
            <p className={`notice${notice ? ' notice--on' : ''}`} role="status" aria-live="polite">
              {notice ?? ''}
            </p>
            <button
              type="button"
              className="revert"
              disabled={!status.pinned || busy}
              onClick={handleRevert}
            >
              回滚
            </button>
          </div>
        </div>

        <ResultList candidates={candidates} selectedIp={selected} onSelect={handleSelect} />
      </main>
    </div>
  );
}
