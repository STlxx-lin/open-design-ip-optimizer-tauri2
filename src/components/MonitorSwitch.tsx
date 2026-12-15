import { useRef, useState } from 'react';
import type { PointerEvent } from 'react';
import { DRAG_THRESHOLD, rubberBand } from '../lib/drag';

const TRAVEL = 18;

interface Props {
  checked: boolean;
  onChange(next: boolean): void;
}

export function MonitorSwitch({ checked, onChange }: Props) {
  const [offset, setOffset] = useState<number | null>(null);
  const dragging = useRef(false);
  const origin = useRef({ x: 0, pos: 0, moved: false });

  const draggingNow = offset !== null;
  const on = draggingNow ? offset > TRAVEL / 2 : checked;
  const position = offset ?? (checked ? TRAVEL : 0);

  const handlePointerDown = (event: PointerEvent<HTMLButtonElement>) => {
    event.currentTarget.setPointerCapture(event.pointerId);
    dragging.current = true;
    origin.current = { x: event.clientX, pos: checked ? TRAVEL : 0, moved: false };
    setOffset(origin.current.pos);
  };

  const handlePointerMove = (event: PointerEvent<HTMLButtonElement>) => {
    if (!dragging.current) return;
    const delta = event.clientX - origin.current.x;
    if (Math.abs(delta) > DRAG_THRESHOLD) origin.current.moved = true;
    setOffset(rubberBand(origin.current.pos + delta, 0, TRAVEL));
  };

  const handlePointerUp = () => {
    if (!dragging.current) return;
    dragging.current = false;
    const moved = origin.current.moved;
    const released = offset ?? 0;
    setOffset(null);
    const next = moved ? released > TRAVEL / 2 : !checked;
    if (next !== checked) onChange(next);
  };

  const handlePointerCancel = () => {
    dragging.current = false;
    setOffset(null);
  };

  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label="监控"
      className={`switch${on ? ' switch--on' : ''}${draggingNow ? ' switch--dragging' : ''}`}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={handlePointerCancel}
      onKeyDown={(event) => {
        if (event.key === ' ' || event.key === 'Enter') {
          event.preventDefault();
          onChange(!checked);
        }
      }}
    >
      <span className="switch__thumb" style={{ transform: `translateX(${position}px)` }} />
    </button>
  );
}
