import { useTween } from '../hooks/useTween';
import type { Line, LineKey } from '../types';
import { LineSegmented } from './LineSegmented';

interface Props {
  line: Line;
  active: LineKey;
  onActiveChange(next: LineKey): void;
}

/** 雕塑级焦点：当前线路的 p50 延迟。 */
export function FocalStatus({ line, active, onActiveChange }: Props) {
  const p50 = useTween(line.p50);

  return (
    <section className="focal">
      <div className="focal__label">
        <span className="dot" aria-hidden="true" />
        当前线路
      </div>

      <LineSegmented value={active} onChange={onActiveChange} />

      <div className="focal__value">
        <span className="focal__num num">{p50}</span>
        <span className="focal__unit">ms</span>
      </div>

      <div className="focal__line">
        <span className="focal__ip num">{line.ip}</span>
        <span className="focal__colo">{line.colo}</span>
      </div>
    </section>
  );
}
