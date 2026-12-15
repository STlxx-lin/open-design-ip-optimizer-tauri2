import { MonitorSwitch } from './MonitorSwitch';

interface Props {
  monitor: boolean;
  onMonitorChange(next: boolean): void;
}

export function TopBar({ monitor, onMonitorChange }: Props) {
  return (
    <header className="topbar">
      <span className="wordmark">open-design IP 优选</span>

      <div className="monitor">
        <span className="monitor__label">监控</span>
        <MonitorSwitch checked={monitor} onChange={onMonitorChange} />
      </div>
    </header>
  );
}
