import { MonitorSwitch } from './MonitorSwitch';

interface Props {
  monitor: boolean;
  proxyWarn: boolean;
  onMonitorChange(next: boolean): void;
}

export function TopBar({ monitor, proxyWarn, onMonitorChange }: Props) {
  return (
    <header className="topbar">
      <span className="wordmark">open-design IP 优选</span>

      <div className="topbar__right">
        {proxyWarn && <span className="proxy-warn">代理接管中，TUN 下 hosts 可能不生效</span>}
        <div className="monitor">
          <span className="monitor__label">监控</span>
          <MonitorSwitch checked={monitor} onChange={onMonitorChange} />
        </div>
      </div>
    </header>
  );
}
